import { BULK_CONFIRM_THRESHOLD, eventMark, eventRef, markTarget, type AppAction, type NodeRef } from './actions';
import type { PublicFeedEvent } from './event-feed';
import { eventProgress } from './event-parts';
import { UNKNOWN_DEVICE, compareHlc, recordHlc } from './hlc';
import type { LinkIndex } from './link-index';
import { questMarkId, questMarkIndex, type CatalogQuest } from './quests';
import type { AppState, CustomQuest, GameEvent, Note, QuestMark, QuestState } from './types';

/**
 * The to-do tree of one game: four lanes of nodes built from the quest catalog,
 * the event rows, the feed's tree links and the player's marks. Pure; nothing
 * here writes state. A tick goes through `planNodeTick`, which returns the
 * shared action to apply.
 */

export type TreeLaneId = 'story' | 'events' | 'endgame' | 'miliastra';
export const TREE_LANES: readonly TreeLaneId[] = ['story', 'events', 'endgame', 'miliastra'];
const LANE_TITLES: Record<TreeLaneId, string> = {
  story: 'Story',
  events: 'This patch',
  endgame: 'Endgame',
  miliastra: 'Miliastra',
};

export type TreeNodeKind = 'lane' | 'series' | 'quest' | 'part' | 'event' | 'custom' | 'group';
export type TreeStatus = 'todo' | 'partial' | 'done' | 'skipped';

export interface TreeNode {
  ref: NodeRef;
  kind: TreeNodeKind;
  title: string;
  lane: TreeLaneId;
  parentRef: NodeRef | null;
  /** 0 for a lane. */
  depth: number;
  children: TreeNode[];
  /** The node's own mark (an event's own progress), before covering and rollup. */
  own: QuestState | null;
  /** What the row shows: a covering ancestor first, then its own mark, then its children. */
  status: TreeStatus;
  /** The ancestor whose done or skipped mark covers this node. */
  coveredBy?: NodeRef;
  /** Done because the quest it rewards is done; computed on read, never stored. */
  derived?: 'quest';
  derivedFrom?: NodeRef;
  /** Has a checkbox. Lanes do not. */
  checkable: boolean;
  /** Checkable leaves under (or at) this node, and how many of them read done or skipped. */
  counts: { done: number; total: number };
  notes: Note[];
  questId?: string;
  partId?: string;
  eventId?: string;
  sourceKey?: string;
  family?: string;
  series?: string;
  version?: string | null;
  start?: number;
  end?: number;
  flagship?: boolean;
  /** A catalog quest's prerequisites in the catalog. */
  requires?: NodeRef[];
  /** Prerequisites still unfinished; absent once the quest itself is finished or covered. */
  lockedBy?: TreeLink[];
  /** Read-time aliases: a feed event and the catalog quest or part it links to, both ways. */
  related?: TreeRelated[];
  /** When the node's own mark was last written, and by which device. */
  markedAt?: number;
  markedDevice?: string;
}

export interface TreeLink {
  ref: NodeRef;
  title: string;
}

export interface TreeRelated extends TreeLink {
  kind: 'event' | 'quest';
}

/** A passive bonus (double drops): shown in "Active now", never a row or a checkbox. */
export interface TreePassiveItem {
  ref: NodeRef;
  eventId: string;
  sourceKey?: string;
  title: string;
  start: number;
  end: number;
}

/** The feed's tree links for one event (feed v2). */
export type TreeFeedMeta = Pick<PublicFeedEvent, 'sourceKey' | 'parent' | 'family' | 'flagship' | 'passive' | 'quest'>;

export interface GameTreeInput {
  /** The game row (account). */
  gameId: string;
  /** Its preset ('genshin', 'hsr', 'zzz', 'wuwa' …); only Genshin has a Miliastra lane. */
  presetKey?: string | null;
  state: Pick<AppState, 'events' | 'questMarks' | 'customQuests' | 'notes'>;
  /** The game's quest catalog; absent for a game without one. */
  catalog?: readonly CatalogQuest[] | null;
  feed?: { events: readonly TreeFeedMeta[]; renamed?: Readonly<Record<string, string>> } | null;
  now: number;
  showMiliastra?: boolean;
}

export interface GameTree {
  gameId: string;
  lanes: TreeNode[];
  activeNow: TreePassiveItem[];
  /** Custom quests whose parent no longer exists, with their own children. */
  looseEnds: TreeNode[];
  /** The game's notes that are not attached to a node here. */
  unattachedNotes: Note[];
  nodesByRef: ReadonlyMap<NodeRef, TreeNode>;
  /** The newest numeric version in the catalog ("7.3"), for "New this patch". */
  latestVersion: string | null;
  summary: {
    lanes: Record<TreeLaneId, { done: number; total: number }>;
    activeNow: number;
    looseEnds: number;
    unattachedNotes: number;
  };
}

/** A series ref from its name: `ser:<slug>`. The same name always gives the same ref. */
export function seriesRef(series: string | null | undefined): NodeRef {
  const slug = (series ?? '')
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 116);
  return `ser:${slug || 'other'}`;
}

const finished = (state: QuestState | null | undefined) => state === 'done' || state === 'skipped';

/** Live marks of one game, by mark id, plus a reader for any node ref. */
function markReader(marks: readonly QuestMark[], gameId: string) {
  const index = questMarkIndex(marks as QuestMark[], gameId);
  return {
    index,
    of(ref: NodeRef): QuestState | null {
      const target = markTarget(ref);
      return target ? (index.get(questMarkId(gameId, target.questId, target.partId)) ?? null) : null;
    },
  };
}

function node(
  ref: NodeRef,
  kind: TreeNodeKind,
  title: string,
  lane: TreeLaneId,
  extra: Partial<TreeNode> = {},
): TreeNode {
  return {
    ref,
    kind,
    title,
    lane,
    parentRef: null,
    depth: 0,
    children: [],
    own: null,
    status: 'todo',
    checkable: kind !== 'lane',
    counts: { done: 0, total: 0 },
    notes: [],
    ...extra,
  };
}

function eventProgressState(progress: 'none' | 'partial' | 'done'): QuestState | null {
  return progress === 'done' ? 'done' : progress === 'partial' ? 'partial' : null;
}

/** The event's progress, reading marks under both its own and its renamed source key. */
function eventOwn(
  state: Pick<AppState, 'questMarks'>,
  event: GameEvent,
  canonical: string | undefined,
): { own: QuestState | null; marked: boolean } {
  const original = eventMark(state, event);
  const renamed =
    canonical && canonical !== event.sourceKey ? eventMark(state, { ...event, sourceKey: canonical }) : undefined;
  const mark =
    original && renamed
      ? compareHlc(recordHlc(renamed), recordHlc(original)) > 0
        ? renamed
        : original
      : (renamed ?? original);
  // A mark is the authority once there is one; a cleared mark reads as not started.
  if (mark) return { own: mark.deleted ? null : mark.state, marked: true };
  return { own: eventProgressState(eventProgress(event)), marked: false };
}

/** Orders "4.10" after "4.9"; anything not numeric sorts first. */
export function compareVersions(a: string | null | undefined, b: string | null | undefined): number {
  const parse = (value: string | null | undefined) =>
    value && /^\d+(?:\.\d+)*$/.test(value.trim()) ? value.trim().split('.').map(Number) : null;
  const left = parse(a);
  const right = parse(b);
  if (!left || !right) return Number(Boolean(left)) - Number(Boolean(right));
  for (let i = 0; i < Math.max(left.length, right.length); i++) {
    const diff = (left[i] ?? 0) - (right[i] ?? 0);
    if (diff) return diff;
  }
  return 0;
}

/** The newest numeric version among the catalog's quests, or null. */
export function latestCatalogVersion(catalog: readonly Pick<CatalogQuest, 'version'>[]): string | null {
  let latest: string | null = null;
  for (const quest of catalog)
    if (quest.version && compareVersions(quest.version, latest) > 0 && /^\d/.test(quest.version))
      latest = quest.version;
  return latest;
}

/** The live mark row behind a ref, for when and where it was written. */
function markRow(marks: readonly QuestMark[], gameId: string): (ref: NodeRef) => QuestMark | undefined {
  const byId = new Map<string, QuestMark>();
  for (const mark of marks) if (mark.gameId === gameId && !mark.deleted) byId.set(mark.id, mark);
  return (ref) => {
    const target = markTarget(ref);
    return target ? byId.get(questMarkId(gameId, target.questId, target.partId)) : undefined;
  };
}

export function buildGameTree(input: GameTreeInput): GameTree {
  const { gameId, state, now } = input;
  const marks = markReader(state.questMarks ?? [], gameId);
  const renamed = input.feed?.renamed ?? {};
  const canonicalKey = (key: string | undefined) => (key ? (renamed[key] ?? key) : key);
  const resolveRef = (ref: string) =>
    ref.startsWith('ev:id:') || !ref.startsWith('ev:') ? ref : `ev:${canonicalKey(ref.slice(3))}`;
  const meta = new Map<string, TreeFeedMeta>();
  for (const item of input.feed?.events ?? []) meta.set(canonicalKey(item.sourceKey)!, item);
  const nodesByRef = new Map<NodeRef, TreeNode>();
  const register = (item: TreeNode): boolean => {
    if (nodesByRef.has(item.ref)) return false;
    nodesByRef.set(item.ref, item);
    return true;
  };
  const lanes = Object.fromEntries(
    TREE_LANES.map((id) => [id, node(`lane:${id}`, 'lane', LANE_TITLES[id], id)]),
  ) as Record<TreeLaneId, TreeNode>;
  for (const lane of Object.values(lanes)) register(lane);
  const attach = (parent: TreeNode, child: TreeNode) => {
    child.parentRef = parent.ref;
    child.lane = parent.lane;
    parent.children.push(child);
  };

  // ── Story: series → quest → part ──
  const catalog = input.catalog ?? [];
  const catalogById = new Map(catalog.map((quest) => [quest.id, quest]));
  const seriesNode = (name: string | null | undefined): TreeNode => {
    const ref = seriesRef(name);
    const existing = nodesByRef.get(ref);
    if (existing) return existing;
    const created = node(ref, 'series', name || 'Other', 'story', { series: name ?? undefined, own: marks.of(ref) });
    register(created);
    attach(lanes.story, created);
    return created;
  };
  for (const quest of catalog) {
    const questNode = node(quest.id, 'quest', quest.title, 'story', {
      questId: quest.id,
      own: marks.of(quest.id),
      series: quest.series ?? undefined,
      version: quest.version ?? null,
    });
    if (!register(questNode)) continue;
    attach(seriesNode(quest.series), questNode);
    for (const part of quest.parts) {
      const ref = `${quest.id}|${part.id}`;
      const partNode = node(ref, 'part', part.title, 'story', {
        questId: quest.id,
        partId: part.id,
        own: marks.of(ref),
      });
      if (register(partNode)) attach(questNode, partNode);
    }
  }

  // ── Events ──
  const activeNow: TreePassiveItem[] = [];
  const timed: { event: GameEvent; node: TreeNode; parent?: string }[] = [];
  const families = new Map<string, { event: GameEvent; node: TreeNode }[]>();
  const miliastra: TreeNode[] = [];
  let miliastraTouched = false;
  const isGenshin = input.presetKey === 'genshin';
  const questDone = (link: { id: string; part?: string }): boolean => {
    const quest = catalogById.get(link.id);
    if (!quest) return false;
    if (finished(marks.of(seriesRef(quest.series))) || finished(marks.of(quest.id))) return true;
    if (link.part != null) return finished(marks.of(`${quest.id}|${link.part}`));
    return quest.parts.every((part) => finished(marks.of(`${quest.id}|${part.id}`)));
  };
  for (const event of state.events ?? []) {
    if (event.deleted || event.gameId !== gameId) continue;
    if (event.type === 'banner' || event.type === 'maintenance' || event.type === 'livestream') continue;
    const key = canonicalKey(event.sourceKey);
    const info = key ? meta.get(key) : undefined;
    const ref = eventRef({ id: event.id, sourceKey: key });
    const live = event.start <= now && now < event.end;
    if (info?.passive) {
      if (live)
        activeNow.push({
          ref,
          eventId: event.id,
          sourceKey: key,
          title: event.name,
          start: event.start,
          end: event.end,
        });
      continue;
    }
    const { own } = eventOwn(state, event, key);
    const eventNode = node(ref, 'event', event.name, 'events', {
      own,
      eventId: event.id,
      ...(key ? { sourceKey: key } : {}),
      ...(info?.family ? { family: info.family } : {}),
      ...(info?.flagship ? { flagship: true } : {}),
      start: event.start,
      end: event.end,
    });
    // Read-time only: any own mark wins, and a cleared one (an Undo) falls back to the quest again.
    if (own == null && info?.quest && questDone(info.quest)) {
      eventNode.derived = 'quest';
      eventNode.derivedFrom = info.quest.part != null ? `${info.quest.id}|${info.quest.part}` : info.quest.id;
    }
    if (isGenshin && event.category === 'miliastra') {
      if (own != null) miliastraTouched = true;
      if (event.end > now && register(eventNode)) miliastra.push(eventNode);
      continue;
    }
    if (event.type === 'cycle') {
      const family = info?.family ?? `cycle:${seriesRef(event.name).slice(4)}`;
      const list = families.get(family) ?? [];
      list.push({ event, node: { ...eventNode, family } });
      families.set(family, list);
      continue;
    }
    if (event.end <= now) continue;
    if (register(eventNode))
      timed.push({ event, node: eventNode, parent: info?.parent ? canonicalKey(info.parent) : undefined });
  }
  timed.sort(
    (a, b) =>
      Number(Boolean(b.node.flagship)) - Number(Boolean(a.node.flagship)) ||
      a.event.start - b.event.start ||
      a.event.name.localeCompare(b.event.name),
  );
  const bySource = new Map(
    timed.filter((item) => item.node.sourceKey).map((item) => [item.node.sourceKey!, item.node]),
  );
  for (const item of timed) {
    const parent = item.parent ? bySource.get(item.parent) : undefined;
    attach(parent && parent !== item.node ? parent : lanes.events, item.node);
  }
  // One leaf per recurring family: the cycle running now, else the next one.
  const endgame: TreeNode[] = [];
  for (const list of families.values()) {
    const current =
      list.find(({ event }) => event.start <= now && now < event.end) ??
      list.filter(({ event }) => event.start > now).sort((a, b) => a.event.start - b.event.start)[0];
    if (current && register(current.node)) endgame.push(current.node);
  }
  endgame.sort((a, b) => a.end! - b.end! || a.title.localeCompare(b.title));
  for (const item of endgame) attach(lanes.endgame, item);
  const showMiliastra = isGenshin && (input.showMiliastra === true || miliastraTouched);
  if (showMiliastra) for (const item of miliastra) attach(lanes.miliastra, item);
  else for (const item of miliastra) nodesByRef.delete(item.ref);

  // ── Custom quests: under their parent, a series of the story lane, or Loose ends ──
  const customs = (state.customQuests ?? []).filter((quest) => !quest.deleted && quest.gameId === gameId);
  const customNodes = new Map<string, { quest: CustomQuest; node: TreeNode }>();
  for (const quest of customs) {
    const ref = `my:${quest.id}`;
    const group = quest.nodeKind === 'group';
    const customNode = node(ref, group ? 'group' : 'custom', quest.title, 'story', {
      questId: ref,
      own: marks.of(ref),
      ...(quest.series ? { series: quest.series } : {}),
    });
    if (!register(customNode)) continue;
    if (!group) {
      for (const part of quest.parts ?? []) {
        const partRef = `${ref}|${part.id}`;
        const partNode = node(partRef, 'part', part.title, 'story', {
          questId: ref,
          partId: part.id,
          own: marks.of(partRef),
        });
        if (register(partNode)) attach(customNode, partNode);
      }
    }
    customNodes.set(ref, { quest, node: customNode });
  }
  const looseEnds: TreeNode[] = [];
  const reaches = (from: string, target: string): boolean => {
    // Whether `from`'s chain of custom parents leads back to `target` (a cycle).
    const seen = new Set<string>();
    let at: string | undefined = from;
    while (at && customNodes.has(at) && !seen.has(at)) {
      if (at === target) return true;
      seen.add(at);
      const parentRef: string | undefined = customNodes.get(at)!.quest.parentRef;
      at = parentRef ? resolveRef(parentRef) : undefined;
    }
    return false;
  };
  for (const { quest, node: customNode } of customNodes.values()) {
    if (quest.parentRef) {
      const parentRef = resolveRef(quest.parentRef);
      const parent = nodesByRef.get(parentRef);
      if (parent && parent.kind !== 'lane' && !reaches(parentRef, customNode.ref)) attach(parent, customNode);
      else looseEnds.push(customNode);
    } else attach(seriesNode(quest.series ?? 'My quests'), customNode);
  }

  // ── Notes ──
  const unattachedNotes: Note[] = [];
  for (const note of state.notes ?? []) {
    if (note.deleted || note.gameId !== gameId) continue;
    const target = note.attachRef ? nodesByRef.get(resolveRef(note.attachRef)) : undefined;
    if (target && target.kind !== 'lane') target.notes.push(note);
    else unattachedNotes.push(note);
  }

  // ── Covering, rollup and depth ──
  const settle = (item: TreeNode, depth: number, cover: { ref: NodeRef; state: QuestState } | null): void => {
    item.depth = depth;
    let childCover = cover;
    if (cover) {
      item.coveredBy = cover.ref;
      item.status = cover.state === 'skipped' ? 'skipped' : 'done';
    } else if (finished(item.own)) {
      item.status = item.own as 'done' | 'skipped';
      childCover = { ref: item.ref, state: item.own! };
    }
    for (const child of item.children) {
      child.parentRef = item.ref;
      child.lane = item.lane;
      settle(child, depth + 1, childCover);
    }
    if (item.children.length) {
      item.counts = item.children.reduce(
        (sum, child) => ({ done: sum.done + child.counts.done, total: sum.total + child.counts.total }),
        { done: 0, total: 0 },
      );
    } else if (item.checkable) {
      item.counts = { done: 0, total: 1 };
    }
    if (!cover && !finished(item.own)) {
      if (!item.children.length) {
        item.status = item.derived ? 'done' : item.own === 'partial' ? 'partial' : 'todo';
      } else {
        const statuses = item.children.map((child) => child.status);
        item.status = statuses.every((status) => status === 'done' || status === 'skipped')
          ? 'done'
          : item.own === 'partial' || statuses.some((status) => status !== 'todo')
            ? 'partial'
            : 'todo';
      }
    }
    if (!item.children.length && item.checkable && (item.status === 'done' || item.status === 'skipped'))
      item.counts = { done: 1, total: 1 };
  };
  const laneList = TREE_LANES.filter((id) => id !== 'miliastra' || showMiliastra).map((id) => lanes[id]);
  if (!showMiliastra) nodesByRef.delete(lanes.miliastra.ref);
  for (const lane of laneList) settle(lane, 0, null);
  for (const loose of looseEnds) {
    loose.parentRef = null;
    settle(loose, 1, null);
  }

  // ── Locks: a catalog quest whose prerequisites are unfinished ──
  for (const quest of catalog) {
    const item = nodesByRef.get(quest.id);
    if (!item || item.kind !== 'quest') continue;
    const requires = quest.requires.filter((id) => catalogById.has(id) && id !== quest.id);
    if (!requires.length) continue;
    item.requires = requires;
    if (item.status === 'done' || item.status === 'skipped' || item.coveredBy) continue;
    const lockedBy = requires
      .map((id) => nodesByRef.get(id))
      .filter((req): req is TreeNode => req != null && req.status !== 'done' && req.status !== 'skipped')
      .map((req) => ({ ref: req.ref, title: req.title }));
    if (lockedBy.length) item.lockedBy = lockedBy;
  }

  // ── Related: a feed event and the quest it links to, both ways ──
  for (const event of state.events ?? []) {
    if (event.deleted || event.gameId !== gameId) continue;
    const key = canonicalKey(event.sourceKey);
    const link = key ? meta.get(key)?.quest : undefined;
    if (!link) continue;
    const eventNode = nodesByRef.get(eventRef({ id: event.id, sourceKey: key }));
    const questNode = nodesByRef.get(link.part != null ? `${link.id}|${link.part}` : link.id);
    if (!eventNode || !questNode || eventNode.eventId !== event.id) continue;
    const add = (from: TreeNode, to: TreeNode, kind: TreeRelated['kind']) => {
      const list = (from.related ??= []);
      if (!list.some((item) => item.ref === to.ref)) list.push({ ref: to.ref, title: to.title, kind });
    };
    add(eventNode, questNode, 'quest');
    add(questNode, eventNode, 'event');
  }

  // ── Provenance: when and where each node's own mark was written ──
  const rowOf = markRow(state.questMarks ?? [], gameId);
  const eventById = new Map((state.events ?? []).map((event) => [event.id, event]));
  for (const item of nodesByRef.values()) {
    if (item.kind === 'lane') continue;
    const row =
      item.kind === 'event' && item.eventId
        ? (() => {
            const event = eventById.get(item.eventId);
            const mark = event
              ? eventMark(state, { ...event, sourceKey: item.sourceKey ?? event.sourceKey })
              : undefined;
            return mark && !mark.deleted ? mark : undefined;
          })()
        : rowOf(item.ref);
    if (!row) continue;
    item.markedAt = row.hlc?.wall ?? row.updatedAt;
    const device = row.hlc?.device ?? row.deviceId;
    if (device && device !== UNKNOWN_DEVICE) item.markedDevice = device;
  }

  return {
    gameId,
    lanes: laneList,
    latestVersion: latestCatalogVersion(catalog),
    activeNow,
    looseEnds,
    unattachedNotes,
    nodesByRef,
    summary: {
      lanes: Object.fromEntries(TREE_LANES.map((id) => [id, { ...lanes[id].counts }])) as GameTree['summary']['lanes'],
      activeNow: activeNow.length,
      looseEnds: looseEnds.length,
      unattachedNotes: unattachedNotes.length,
    },
  };
}

// ── Visible rows ──────────────────────────────────────────────────────────

export interface VisibleTreeRow {
  ref: NodeRef;
  title: string;
  kind: TreeNodeKind;
  lane: TreeLaneId;
  /** Depth in the tree (0 = lane). */
  depth: number;
  /** Indent level to draw, capped at `maxIndent` below the current root. */
  indent: number;
  hasChildren: boolean;
  expanded: boolean;
  status: TreeStatus;
  checkable: boolean;
  counts: { done: number; total: number };
  coveredBy?: NodeRef;
  derived?: 'quest';
  noteCount: number;
  /** The row's own title matched the search. */
  match?: boolean;
  requires?: NodeRef[];
  lockedBy?: TreeLink[];
  related?: TreeRelated[];
  markedAt?: number;
  markedDevice?: string;
}

export interface TreeBreadcrumb {
  ref: NodeRef;
  title: string;
}

export interface FlattenOptions {
  expanded: ReadonlySet<string>;
  /** Show this node's children as the roots (Notion-style zoom-in). */
  zoomRef?: string | null;
  hideDone?: boolean;
  search?: string;
  lane?: TreeLaneId | 'all';
  /** Indent levels drawn below the root; deeper rows keep the last level. Default 2. */
  maxIndent?: number;
  /** "New this patch": events running now and quests of the catalog's latest version, with their branches. */
  newOnly?: boolean;
  /** The clock `newOnly` reads; defaults to now. */
  now?: number;
  /** Keep only branches where at least one node (or an ancestor of it) satisfies this predicate. */
  only?: (node: TreeNode) => boolean;
}

const fold = (value: string) =>
  value
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

/**
 * The rows to draw, in order: lanes are section headers and always open; any
 * other node shows its children when its ref is in `expanded`, or when a search
 * match sits below it.
 */
export function flattenVisibleTree(
  tree: GameTree,
  options: FlattenOptions,
): { rows: VisibleTreeRow[]; breadcrumbs: TreeBreadcrumb[] } {
  const maxIndent = options.maxIndent ?? 2;
  const lane = options.lane ?? 'all';
  const zoom = options.zoomRef ? tree.nodesByRef.get(options.zoomRef) : undefined;
  const breadcrumbs: TreeBreadcrumb[] = [];
  for (let at: TreeNode | undefined = zoom; at; at = at.parentRef ? tree.nodesByRef.get(at.parentRef) : undefined)
    breadcrumbs.unshift({ ref: at.ref, title: at.title });
  let roots: TreeNode[];
  if (zoom) roots = zoom.children;
  else if (lane === 'all') roots = tree.lanes;
  else roots = tree.lanes.find((item) => item.lane === lane)?.children ?? [];
  const baseDepth = zoom ? zoom.depth + 1 : lane === 'all' ? 0 : 1;
  const needle = fold(options.search?.trim() ?? '');
  const hidden = (item: TreeNode) => options.hideDone === true && (item.status === 'done' || item.status === 'skipped');
  // Nodes with a match at or below them, so their branch opens.
  const matched = new Set<TreeNode>();
  const own = new Set<TreeNode>();
  const scan = (item: TreeNode): boolean => {
    if (hidden(item) && item.kind !== 'lane') return false;
    let hit = fold(item.title).includes(needle);
    if (hit) own.add(item);
    for (const child of item.children) if (scan(child)) hit = true;
    if (hit) matched.add(item);
    return hit;
  };
  if (needle) for (const root of roots) scan(root);
  const markBranch = (predicate: (item: TreeNode) => boolean) => {
    const keep = new Set<TreeNode>();
    const leadsTo = new Set<TreeNode>();
    const mark = (item: TreeNode, inherited: boolean): boolean => {
      const self = inherited || predicate(item);
      let hit = self;
      for (const child of item.children) if (mark(child, self)) hit = true;
      if (hit) keep.add(item);
      if (hit && !self) leadsTo.add(item);
      return hit;
    };
    for (const root of roots) mark(root, false);
    return { keep, leadsTo };
  };
  const at = options.now ?? Date.now();
  // "New this patch": nodes that are new themselves, everything under them, and the branches above them.
  const fresh = options.newOnly
    ? markBranch(
        (item) =>
          (item.kind === 'event' && item.start != null && item.end != null && item.start <= at && at < item.end) ||
          (item.kind === 'quest' && tree.latestVersion != null && item.version === tree.latestVersion),
      )
    : null;
  const only = options.only ? markBranch(options.only) : null;
  const keepItem = (item: TreeNode) =>
    !hidden(item) &&
    (!needle || matched.has(item)) &&
    (!fresh || fresh.keep.has(item)) &&
    (!only || only.keep.has(item));
  const rows: VisibleTreeRow[] = [];
  const visit = (item: TreeNode) => {
    if (item.kind !== 'lane' && hidden(item)) return;
    if (needle && !matched.has(item)) return;
    if (fresh && !fresh.keep.has(item)) return;
    if (only && !only.keep.has(item)) return;
    const isLane = item.kind === 'lane';
    const expanded =
      isLane ||
      (needle ? item.children.some((child) => matched.has(child)) : options.expanded.has(item.ref)) ||
      Boolean(fresh?.leadsTo.has(item)) ||
      Boolean(only?.leadsTo.has(item));
    if (isLane && !item.children.some(keepItem)) return;
    rows.push({
      ref: item.ref,
      title: item.title,
      kind: item.kind,
      lane: item.lane,
      depth: item.depth,
      indent: Math.min(Math.max(0, item.depth - baseDepth), maxIndent),
      hasChildren: item.children.length > 0,
      expanded: expanded && item.children.length > 0,
      status: item.status,
      checkable: item.checkable,
      counts: item.counts,
      ...(item.coveredBy ? { coveredBy: item.coveredBy } : {}),
      ...(item.derived ? { derived: item.derived } : {}),
      noteCount: item.notes.length,
      ...(needle && own.has(item) ? { match: true } : {}),
      ...(item.requires ? { requires: item.requires } : {}),
      ...(item.lockedBy ? { lockedBy: item.lockedBy } : {}),
      ...(item.related ? { related: item.related } : {}),
      ...(item.markedAt != null ? { markedAt: item.markedAt } : {}),
      ...(item.markedDevice ? { markedDevice: item.markedDevice } : {}),
    });
    if (expanded) for (const child of item.children) visit(child);
  };
  for (const root of roots) visit(root);
  return { rows, breadcrumbs };
}

// ── Ticks ─────────────────────────────────────────────────────────────────

/** The most siblings one untick under a covering mark may write. */
export const MAX_FAN_OUT = 200;

export interface NodeTickPlan {
  action: AppAction | null;
  /** Siblings that get their own mark (N − 1); 0 for a plain tick. */
  fanOutCount: number;
  requiresConfirm: boolean;
  toastText?: string;
}

/**
 * The action that sets one node to `nextState`.
 *
 * Ticking a parent writes one covering mark, and its children keep their own
 * marks for when it is unticked. Unticking (or changing) a node that a parent
 * covers clears the covering marks above it and gives each sibling along the
 * way the covered state as its own mark, as one `track.markMany`, so the rest
 * stays done. Past BULK_CONFIRM_THRESHOLD siblings the UI asks first; past
 * MAX_FAN_OUT the plan refuses.
 */
export function planNodeTick(
  tree: GameTree,
  state: Pick<AppState, 'questMarks'>,
  gameId: string,
  ref: NodeRef,
  nextState: QuestState | null,
): NodeTickPlan {
  const none: NodeTickPlan = { action: null, fanOutCount: 0, requiresConfirm: false };
  const target = tree.nodesByRef.get(ref);
  if (!target || !target.checkable) return none;
  const live = markReader(state.questMarks ?? [], gameId);
  // Events read their progress from the tree (it includes legacy rows); other nodes from the latest marks.
  const ownOf = (item: TreeNode) => (item.kind === 'event' ? item.own : live.of(item.ref));
  if (target.coveredBy) {
    const root = tree.nodesByRef.get(target.coveredBy);
    const cover = root ? ownOf(root) : null;
    if (root && finished(cover) && cover !== nextState) {
      const path: TreeNode[] = [];
      for (
        let at: TreeNode | undefined = target;
        at && at !== root;
        at = at.parentRef ? tree.nodesByRef.get(at.parentRef) : undefined
      )
        path.unshift(at);
      path.unshift(root);
      const marks: { ref: NodeRef; state: QuestState | null }[] = [];
      let siblings = 0;
      for (let i = 0; i < path.length - 1; i++) {
        const at = path[i]!;
        if (finished(ownOf(at))) marks.push({ ref: at.ref, state: null });
        for (const child of at.children) {
          if (child === path[i + 1] || !child.checkable) continue;
          siblings++;
          if (ownOf(child) !== cover) marks.push({ ref: child.ref, state: cover });
        }
      }
      if (ownOf(target) !== nextState) marks.push({ ref: target.ref, state: nextState });
      if (siblings > MAX_FAN_OUT)
        return {
          action: null,
          fanOutCount: siblings,
          requiresConfirm: false,
          toastText: `${root.title} covers ${siblings} items. Untick it, then tick the ones you finished.`,
        };
      return {
        action: { kind: 'track.markMany', gameId, marks },
        fanOutCount: siblings,
        requiresConfirm: siblings > BULK_CONFIRM_THRESHOLD,
        toastText: `${root.title} reopened · ${siblings} kept ${cover === 'skipped' ? 'skipped' : 'done'}`,
      };
    }
  }
  if (target.derived && target.own == null && nextState == null) {
    const via = target.derivedFrom ? tree.nodesByRef.get(target.derivedFrom) : undefined;
    return { ...none, toastText: `Done via ${via?.title ?? target.derivedFrom}` };
  }
  if (ownOf(target) === nextState) return none;
  return { ...none, action: { kind: 'track.mark', gameId, ref: target.ref, state: nextState } };
}

// ── Today: next story leaves ──────────────────────────────────────────────

export interface StoryLeaf {
  /** `questId|partId`. */
  ref: NodeRef;
  questId: string;
  partId: string;
  title: string;
  questTitle: string;
  series: string | null;
  reason: 'chain' | 'deadline' | 'pinned';
  /** The linked feed event's end, for a deadline leaf. */
  deadline?: number;
  /** Tier A missable achievements linked to the quest, from the link index; absent when none. */
  missableCount?: number;
}

export interface ActiveFeedLink {
  sourceKey: string;
  quest: { id: string; part?: string };
  start?: number;
  end: number;
}

/**
 * What Today pulls from the story lane: at most one next unlocked part per
 * `requires`-chained line of main quests (Archon, Trailblaze, Phaethon,
 * Rover), plus parts linked to a timed feed event running now and parts the
 * player pinned. Unchained pools (Agent Trust, Hollow Deep Dive, Companion
 * Stories, world-quest regions) never enter otherwise.
 */
export function nextUnlockedStoryLeaves(
  catalog: readonly CatalogQuest[],
  marks: readonly QuestMark[],
  gameId: string,
  options: {
    now?: number;
    activeFeedEvents?: readonly ActiveFeedLink[];
    pinnedRefs?: readonly NodeRef[];
    /** The game's link index, for each leaf's Tier A missable count. */
    linkIndex?: Pick<LinkIndex, 'q'> | null;
  } = {},
): StoryLeaf[] {
  const reader = markReader(marks, gameId);
  const byId = new Map(catalog.map((quest) => [quest.id, quest]));
  const covered = (quest: CatalogQuest) =>
    finished(reader.of(seriesRef(quest.series))) || finished(reader.of(quest.id));
  const partDone = (quest: CatalogQuest, partId: string) =>
    covered(quest) || finished(reader.of(`${quest.id}|${partId}`));
  const questDone = (quest: CatalogQuest) => covered(quest) || quest.parts.every((part) => partDone(quest, part.id));
  const leaf = (quest: CatalogQuest, partId: string | undefined, reason: StoryLeaf['reason']): StoryLeaf | null => {
    const part =
      partId != null
        ? quest.parts.find((item) => item.id === partId)
        : quest.parts.find((item) => !partDone(quest, item.id));
    if (!part || partDone(quest, part.id)) return null;
    const missables = options.linkIndex?.q[quest.id]?.[1] ?? 0;
    return {
      ref: `${quest.id}|${part.id}`,
      questId: quest.id,
      partId: part.id,
      title: part.title,
      questTitle: quest.title,
      series: quest.series ?? null,
      reason,
      ...(missables > 0 ? { missableCount: missables } : {}),
    };
  };

  // Lines: connected groups of main quests linked by `requires`. A main quest
  // linked to no other is not a line (HSR's one-off Trailblaze missions).
  const mains = catalog.filter((quest) => quest.kind === 'main');
  const root = new Map(mains.map((quest) => [quest.id, quest.id]));
  const find = (id: string): string => {
    let at = id;
    while (root.get(at) !== at) at = root.get(at)!;
    return at;
  };
  for (const quest of mains)
    for (const required of quest.requires) if (root.has(required)) root.set(find(quest.id), find(required));
  const lines = new Map<string, CatalogQuest[]>();
  for (const quest of mains) {
    const line = lines.get(find(quest.id)) ?? [];
    line.push(quest);
    lines.set(find(quest.id), line);
  }
  const out: StoryLeaf[] = [];
  const seen = new Set<string>();
  const push = (item: StoryLeaf | null, deadline?: number) => {
    if (!item || seen.has(item.ref)) return;
    seen.add(item.ref);
    out.push(deadline != null ? { ...item, deadline } : item);
  };
  for (const line of lines.values()) {
    if (line.length < 2) continue;
    const next = line.find((quest) => !questDone(quest));
    const unlocked = next?.requires.every((id) => !byId.has(id) || questDone(byId.get(id)!));
    if (next && unlocked) push(leaf(next, undefined, 'chain'));
  }
  for (const link of options.activeFeedEvents ?? []) {
    if (options.now != null && ((link.start ?? -Infinity) > options.now || link.end <= options.now)) continue;
    const quest = byId.get(link.quest.id);
    if (quest) push(leaf(quest, link.quest.part, 'deadline'), link.end);
  }
  for (const ref of options.pinnedRefs ?? []) {
    const [questId, partId] = ref.split('|');
    const quest = questId ? byId.get(questId) : undefined;
    if (quest) push(leaf(quest, partId, 'pinned'));
  }
  return out;
}

// ── Bulk catch-up ─────────────────────────────────────────────────────────

/** Whether a catalog quest reads finished: its series or itself marked, or every part. */
function questFinishedBy(reader: ReturnType<typeof markReader>) {
  return (quest: CatalogQuest): boolean =>
    finished(reader.of(seriesRef(quest.series))) ||
    finished(reader.of(quest.id)) ||
    (quest.parts.length > 0 && quest.parts.every((part) => finished(reader.of(`${quest.id}|${part.id}`))));
}

/** One quest-level done mark per quest, as one `track.markMany`; null when there is nothing to mark. */
function markQuestsDone(gameId: string, quests: readonly Pick<CatalogQuest, 'id'>[]): AppAction | null {
  return quests.length
    ? { kind: 'track.markMany', gameId, marks: quests.map((quest) => ({ ref: quest.id, state: 'done' as const })) }
    : null;
}

export interface RequiresClosurePlan {
  /** Unfinished prerequisites, direct and transitive, in catalog order. */
  missing: { id: string; title: string; version: string | null }[];
  action: AppAction | null;
}

/**
 * Everything a quest needs before it, followed through `requires` to the
 * start of its line (cycle-safe), that is not finished yet: the "Mark 23
 * earlier acts done?" offer after a tick. `includeSelf` adds the quest itself
 * when it is unfinished (the first-run "Mark up to here").
 */
export function planRequiresClosure(
  catalog: readonly CatalogQuest[],
  marks: readonly QuestMark[],
  gameId: string,
  questId: string,
  options: { includeSelf?: boolean } = {},
): RequiresClosurePlan {
  const byId = new Map(catalog.map((quest) => [quest.id, quest]));
  const start = byId.get(questId);
  if (!start) return { missing: [], action: null };
  const done = questFinishedBy(markReader(marks, gameId));
  const seen = new Set<string>([questId]);
  const stack = [...start.requires];
  while (stack.length) {
    const id = stack.pop()!;
    if (seen.has(id)) continue;
    seen.add(id);
    const quest = byId.get(id);
    if (quest) stack.push(...quest.requires);
  }
  if (!options.includeSelf) seen.delete(questId);
  const missing = catalog
    .filter((quest) => seen.has(quest.id) && !done(quest))
    .map((quest) => ({ id: quest.id, title: quest.title, version: quest.version ?? null }));
  return { missing, action: markQuestsDone(gameId, missing) };
}

const NUMERIC_VERSION = /^\d+(?:\.\d+)*$/;

/**
 * "Everything before version X.Y": every unfinished quest of a numeric
 * version older than `version`, one quest-level mark each. Quests without a
 * version are never guessed at.
 */
export function planCatchUpBeforeVersion(
  catalog: readonly CatalogQuest[],
  marks: readonly QuestMark[],
  gameId: string,
  version: string,
): { quests: { id: string; title: string; version: string }[]; action: AppAction | null } {
  if (!NUMERIC_VERSION.test(version.trim())) return { quests: [], action: null };
  const done = questFinishedBy(markReader(marks, gameId));
  const quests = catalog
    .filter(
      (quest) =>
        quest.version != null &&
        NUMERIC_VERSION.test(quest.version.trim()) &&
        compareVersions(quest.version, version) < 0 &&
        !done(quest),
    )
    .map((quest) => ({ id: quest.id, title: quest.title, version: quest.version! }));
  return { quests, action: markQuestsDone(gameId, quests) };
}

/**
 * Every unfinished quest of one series or region (both, when both are given),
 * one quest-level mark each. No filter matches nothing.
 */
export function planCatchUpByGroup(
  catalog: readonly CatalogQuest[],
  marks: readonly QuestMark[],
  gameId: string,
  filter: { series?: string; region?: string },
): { quests: { id: string; title: string }[]; action: AppAction | null } {
  const { series, region } = filter;
  if (!series && !region) return { quests: [], action: null };
  const done = questFinishedBy(markReader(marks, gameId));
  const quests = catalog
    .filter((quest) => (!series || quest.series === series) && (!region || quest.region === region) && !done(quest))
    .map((quest) => ({ id: quest.id, title: quest.title }));
  return { quests, action: markQuestsDone(gameId, quests) };
}

/** The catalog's numeric versions, oldest first, once each. */
export function catalogVersions(catalog: readonly Pick<CatalogQuest, 'version'>[]): string[] {
  const versions = new Set<string>();
  for (const quest of catalog)
    if (quest.version != null && NUMERIC_VERSION.test(quest.version.trim())) versions.add(quest.version.trim());
  return [...versions].sort(compareVersions);
}

/** The catalog's regions, alphabetically, once each. */
export function catalogRegions(catalog: readonly Pick<CatalogQuest, 'region'>[]): string[] {
  const regions = new Set<string>();
  for (const quest of catalog) if (quest.region?.trim()) regions.add(quest.region);
  return [...regions].sort((a, b) => a.localeCompare(b));
}

/** The catalog's series, in catalog order, once each. */
export function catalogSeries(catalog: readonly Pick<CatalogQuest, 'series'>[]): string[] {
  const series = new Set<string>();
  for (const quest of catalog) if (quest.series?.trim()) series.add(quest.series);
  return [...series];
}

/** Whether the player has any live mark on the game's story: a catalog series, quest or part. */
export function storyHasAnyMark(
  catalog: readonly Pick<CatalogQuest, 'id' | 'series'>[],
  marks: readonly QuestMark[],
  gameId: string,
): boolean {
  const ids = new Set<string>();
  for (const quest of catalog) {
    ids.add(quest.id);
    ids.add(seriesRef(quest.series));
  }
  return marks.some((mark) => !mark.deleted && mark.gameId === gameId && ids.has(mark.questId));
}
