import { lazy, Suspense, useCallback, useDeferredValue, useEffect, useId, useMemo, useRef, useState } from 'react';
import { DateTime } from 'luxon';
import {
  buildGameTree,
  catalogRegions,
  catalogSeries,
  catalogVersions,
  eventRef,
  flattenVisibleTree,
  isAchievementGame,
  isTierACovered,
  lastPlayDay,
  morningOf,
  planCatchUpBeforeVersion,
  planCatchUpByGroup,
  planNodeTick,
  planRequiresClosure,
  presetForGame,
  shortDuration,
  shownEnd,
  storyHasAnyMark,
  TIER_A_FROM,
  type AppAction,
  type CatalogQuest,
  type CustomQuest,
  type Game,
  type GameEvent,
  type GameTree,
  type LinkIndex,
  type Note,
  type TreeNode,
} from '@memoria/shared';
import { useApp } from '../store';
import { withUndo } from '../codes';
import { useLanSync } from '../lan-sync';
import { useUI, type BacklogAchMode, type BacklogLaneFilter, type BacklogPreset } from '../ui-store';
import { useMediaQuery, useNow } from '../hooks';
import { useEvents } from '../event-status';
import { getLinkIndex } from '../data/link-indexes';
import { useQuestCatalogs } from '../data/quest-catalogs';
import { SEED_EVENTS, SEED_RENAMED } from '../data/seed-feed';
import { openGame } from '../workspace-navigation';
import { fmtDur } from '../util';
import { prefersReducedMotion } from '../flip';
import { gameInk } from '../game-color';
import { duration } from '../motion';
import { useGround } from '../theme';
import { rosterGames } from './roster';
import { Btn, Page, SearchInput, Segmented, Select, TextInput } from './ui';
import { CheckIcon, Pill, Popover, Row, Section, Tick, Toolbar } from './primitives';
import { NightMark } from './NightMark';
import { PageBar, PageBarEnd, PageBarViews, PageTitle } from './shell/PageBar';
import { Sheet } from './Sheet';
import { confirmDialog } from './ConfirmDialog';
import { togglePinned } from './EventPeek';
import { useContextMenu, type ContextMenuEntry } from './workspace/ContextMenu';
import { GameScopeChip } from './workspace/GameScopeChip';
import { GameStrip } from './workspace/GameStrip';
import { GameDrawer, useDrawerShortcut } from './workspace/GameDrawer';
import { Toast } from './workspace/Toast';
import { TreeList, type TreeCrumb, type TreeListRow } from './workspace/TreeList';
import { NoteCard } from './notes/NoteCard';
import { NotesWall as NoteColumns } from './notes/NotesWall';
import { useIdentityColors } from './roster';
import '../notes.css';
import './backlog.css';

const AchievementsView = lazy(() =>
  import('./workspace/AchievementsView').then((module) => ({ default: module.AchievementsView })),
);

export type { BacklogPreset };
export const BACKLOG_PRESETS: { value: BacklogPreset; label: string }[] = [
  { value: 'all', label: 'Tree' },
  { value: 'ending-soon', label: 'Ending soon' },
  { value: 'deadline', label: 'By deadline' },
  { value: 'achievements', label: 'Achievements' },
  { value: 'notes', label: 'Notes' },
];

type LaneFilter = BacklogLaneFilter;
type TreeAchMode = BacklogAchMode;
const DAY = 86_400_000;
/** "Ending soon" looks this far ahead. */
export const ENDING_SOON_MS = 14 * DAY;
/** Types that are never a to-do of their own. */
const NOT_TODO = new Set<GameEvent['type']>(['banner', 'maintenance', 'livestream']);
const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };
const KIND_LABELS: Record<TreeNode['kind'], string> = {
  lane: 'Lane',
  series: 'Series',
  quest: 'Quest',
  part: 'Part',
  event: 'Event',
  custom: 'Your quest',
  group: 'Your group',
};
const STATUS_LABELS: Record<TreeNode['status'], string> = {
  todo: 'Open',
  partial: 'Started',
  done: 'Done',
  skipped: 'Skipped',
};

const presetKeyOf = (game: Game) => game.presetKey ?? presetForGame(game)?.key ?? null;
/** Another device's tick shows where it came from for this long. */
const SYNC_HINT_MS = 10 * 60_000;

/** Who this device is, what to call another one, and where its play day turns. */
interface RowContext {
  localDevice: string;
  deviceName: (id: string) => string;
  tz: string;
  /** Minutes after midnight the play day starts. */
  morning: number;
}

function syncHint(
  row: { markedAt?: number; markedDevice?: string },
  now: number,
  ctx?: RowContext,
): string | undefined {
  if (!ctx || !row.markedDevice || row.markedAt == null || row.markedDevice === ctx.localDevice) return undefined;
  const age = now - row.markedAt;
  if (age >= SYNC_HINT_MS || age < -60_000) return undefined;
  return `from ${ctx.deviceName(row.markedDevice)} ${shortDuration(Math.max(60_000, age))}`;
}

function deadline(msLeft: number): TreeListRow['deadline'] {
  return {
    label: fmtDur(msLeft),
    ...(msLeft < DAY ? { tone: 'danger' as const } : msLeft < 3 * DAY ? { tone: 'warn' as const } : {}),
  };
}

function achCountsFor(
  node: TreeNode | undefined,
  linkIndex: LinkIndex | null | undefined,
): [number, number] | undefined {
  if (!node || !linkIndex) return undefined;
  return (node.questId ? linkIndex.q[node.questId] : undefined) ?? (node.family ? linkIndex.f[node.family] : undefined);
}

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** One bulk write (catch-up, an earlier-acts closure) from the player's own hand, with its Undo. */
function dispatchBulk(action: AppAction | null, text: string): void {
  if (!action) return;
  const undo = useApp.getState().dispatchAction(action, { via: 'bulk' });
  if (undo) useUI.getState().showUndo(text, () => useApp.getState().dispatchAction(undo, { via: 'bulk' }));
}

/** A tree row as the list draws it. */
function listRow(
  tree: GameTree,
  row: ReturnType<typeof flattenVisibleTree>['rows'][number],
  now: number,
  ctx?: RowContext,
  linkIndex?: LinkIndex | null,
  achMode: TreeAchMode = 'missable',
): TreeListRow {
  const node = tree.nodesByRef.get(row.ref);
  const hint = syncHint(row, now, ctx);
  const linked = achCountsFor(node, linkIndex);
  const achCounts = achMode !== 'off' ? linked : undefined;
  // Tier A missables ride on unfinished rows whatever the trophy filter, Off included.
  const missableCount =
    linked && linked[1] > 0 && row.status !== 'done' && row.status !== 'skipped' ? linked[1] : undefined;
  const achBadge =
    achCounts && achCounts[0] > 0
      ? achCounts[1] > 0 && achMode === 'missable'
        ? `🏆 ${achCounts[0]} · ★${achCounts[1]}`
        : `🏆 ${achCounts[0]}`
      : null;
  const badges = [
    ...(node?.flagship ? ['Main event'] : []),
    ...(achBadge ? [achBadge] : []),
    ...(row.noteCount ? [`${row.noteCount} ${row.noteCount === 1 ? 'note' : 'notes'}`] : []),
  ];
  return {
    ref: row.ref,
    kind: row.kind,
    title: row.title,
    indent: row.indent,
    hasChildren: row.hasChildren,
    expanded: row.expanded,
    status: row.status,
    ...(row.derived ? { derived: row.derived } : {}),
    ...(row.hasChildren && row.counts.total > 1 ? { progress: row.counts } : {}),
    // Still open by its real end; counted down to the end it is shown at (the night before a small-hours end).
    ...(node?.kind === 'event' && node.end != null && node.end > now && row.status !== 'done'
      ? { deadline: deadline(Math.max(0, (ctx ? shownEnd(node.end, now, ctx.tz, ctx.morning) : node.end) - now)) }
      : {}),
    ...(badges.length ? { badges } : {}),
    ...(row.lockedBy?.length ? { lockedBy: row.lockedBy } : {}),
    ...(row.related?.length ? { related: row.related } : {}),
    ...(hint ? { syncHint: hint } : {}),
    ...(missableCount ? { missableCount } : {}),
  };
}

/** Loose ends are a short flat list; their own children open like any tree row. */
function looseRows(
  tree: GameTree,
  expanded: ReadonlySet<string>,
  now: number,
  formerly: (ref: string) => string | undefined,
  ctx?: RowContext,
): TreeListRow[] {
  const rows: TreeListRow[] = [];
  const visit = (node: TreeNode, indent: number) => {
    const open = expanded.has(node.ref);
    const was = indent === 0 ? formerly(node.ref) : undefined;
    const row = listRow(
      tree,
      {
        ref: node.ref,
        title: node.title,
        kind: node.kind,
        lane: node.lane,
        depth: node.depth,
        indent: Math.min(indent, 2),
        hasChildren: node.children.length > 0,
        expanded: open && node.children.length > 0,
        status: node.status,
        checkable: node.checkable,
        counts: node.counts,
        noteCount: node.notes.length,
        ...(node.markedAt != null ? { markedAt: node.markedAt } : {}),
        ...(node.markedDevice ? { markedDevice: node.markedDevice } : {}),
      },
      now,
      ctx,
    );
    rows.push(was ? { ...row, subtitle: `Formerly under ${was}` } : row);
    if (open) for (const child of node.children) visit(child, indent + 1);
  };
  for (const node of tree.looseEnds) visit(node, 0);
  return rows;
}

interface Selection {
  gameId: string;
  ref: string;
}

/** One game's tree as drawn: the zoomed branch, or each lane in scope, and its loose ends. */
interface GameView {
  zoomed: { title: string; rows: TreeListRow[]; crumbs: TreeCrumb[] } | null;
  lanes: { lane: TreeNode; rows: TreeListRow[]; open: number }[];
  loose: TreeListRow[];
}

/** Every row a game's tree shows for the view chosen, built once per change of that view. */
function buildGameView({
  game,
  tree,
  linkIndex,
  expanded,
  zoomRef,
  lane,
  search,
  hideDone,
  newOnly,
  achMode,
  filtering,
  now,
  rowContext,
  customQuests,
}: {
  game: Game;
  tree: GameTree;
  linkIndex: LinkIndex | null | undefined;
  expanded: ReadonlySet<string>;
  zoomRef: string | null;
  lane: LaneFilter;
  search: string;
  hideDone: boolean;
  newOnly: boolean;
  achMode: TreeAchMode;
  filtering: boolean;
  now: number;
  rowContext: RowContext;
  customQuests: readonly CustomQuest[];
}): GameView {
  const only =
    achMode === 'only' && linkIndex ? (node: TreeNode) => Boolean(achCountsFor(node, linkIndex)?.[0]) : undefined;
  const toRow = (row: ReturnType<typeof flattenVisibleTree>['rows'][number]) =>
    listRow(tree, row, now, rowContext, linkIndex, achMode);
  const zoomed = zoomRef ? tree.nodesByRef.get(zoomRef) : undefined;
  if (zoomed) {
    const view = flattenVisibleTree(tree, { expanded, zoomRef, hideDone, search, newOnly, now, only });
    return {
      zoomed: {
        title: zoomed.title,
        rows: view.rows.map(toRow),
        crumbs: [
          { ref: null, label: game.short || game.name },
          ...view.breadcrumbs.map((crumb) => ({ ref: crumb.ref, label: crumb.title })),
        ],
      },
      lanes: [],
      loose: [],
    };
  }
  const lanes = tree.lanes
    .filter((item) => lane === 'all' || item.lane === lane)
    .map((item) => {
      const rows = flattenVisibleTree(tree, {
        expanded,
        lane: item.lane,
        hideDone,
        search,
        newOnly,
        now,
        only,
      }).rows.map(toRow);
      // Filtered, the count is what is left to do among the rows shown, not the whole lane.
      const open = filtering
        ? rows.filter((row) => row.status !== 'done' && row.status !== 'skipped').length
        : item.counts.total - item.counts.done;
      return { lane: item, rows, open };
    });
  const formerly = (ref: string) =>
    customQuests.find((quest) => `my:${quest.id}` === ref && !quest.deleted)?.parentTitle;
  const loose = tree.looseEnds.length > 0 && lane === 'all' ? looseRows(tree, expanded, now, formerly, rowContext) : [];
  return { zoomed: null, lanes, loose };
}

const isTypingIn = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable ||
    Boolean(target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"]')));

/**
 * The Backlog: every quest, event and endgame cycle of the games in scope as
 * one TickTick-style tree per game, plus the deadline views the Calendar's
 * Agenda and Soon used to hold, and the notes not attached to a node.
 */
export function BacklogPage({
  scopedGameId,
  onScopeChange,
  initialPreset = 'all',
  preset: chosenPreset,
  onPresetChange,
  focusRef,
  onFocusHandled,
  onOpenDrawer,
  now: fixedNow,
}: {
  scopedGameId?: string | null;
  onScopeChange?: (gameId: string | null) => void;
  /** The first view, when the page keeps its own. */
  initialPreset?: BacklogPreset;
  /** A controlled view; leave out to let the page keep its own. */
  preset?: BacklogPreset;
  onPresetChange?: (preset: BacklogPreset) => void;
  /** A row to open on: its branch expands and it is selected, then `onFocusHandled` runs. */
  focusRef?: string | null;
  onFocusHandled?: () => void;
  /**
   * The app's one game drawer. Given, the page neither draws its own drawer
   * nor listens for G, which the app then owns.
   */
  onOpenDrawer?: (gameId: string) => void;
  now?: number;
}) {
  const ticking = useNow(60_000);
  const now = fixedNow ?? ticking;
  const allGames = useApp((store) => store.state.games);
  const questMarks = useApp((store) => store.state.questMarks);
  const customQuests = useApp((store) => store.state.customQuests);
  const notes = useApp((store) => store.state.notes);
  const settings = useApp((store) => store.state.settings);
  const remoteFeedRevision = settings.remoteFeedVersion?.revision;
  const localTz = settings.localTz;
  const morning = morningOf(settings);
  const events = useEvents();
  const roster = useMemo(() => rosterGames(allGames), [allGames]);
  const identity = useIdentityColors(allGames);
  const ground = useGround();
  const inkOf = useCallback((game: Game) => gameInk({ ...game, ...identity[game.id] }, ground), [identity, ground]);
  const [ownScope, setOwnScope] = useState<string | null>(null);
  const scope = scopedGameId !== undefined ? scopedGameId : ownScope;
  const scopedGame = scope ? roster.find((game) => game.id === scope) : undefined;
  const setScope = (gameId: string | null) => {
    if (scopedGameId === undefined) setOwnScope(gameId);
    onScopeChange?.(gameId);
  };
  const games = useMemo(() => (scopedGame ? [scopedGame] : roster), [scopedGame, roster]);
  const [ownPreset, setOwnPreset] = useState<BacklogPreset>(initialPreset);
  const preset = chosenPreset ?? ownPreset;
  const setPreset = useCallback(
    (next: BacklogPreset) => {
      if (chosenPreset === undefined) setOwnPreset(next);
      onPresetChange?.(next);
    },
    [chosenPreset, onPresetChange],
  );
  // The view (open branches, zooms, lane, filters) lives for the session, so leaving and coming back keeps it.
  const { expanded, zoom, lane, hideDone, newOnly, achMode } = useUI((ui) => ui.backlogView);
  const setView = useUI((ui) => ui.setBacklogView);
  // Miliastra is opt-in, and the choice is remembered on this device (Settings → Games turns it on too).
  const miliastra = useUI((ui) => ui.showMiliastra);
  const setMiliastra = useUI((ui) => ui.setShowMiliastra);
  const [query, setQuery] = useState('');
  const search = useDeferredValue(query.trim());
  const searchRef = useRef<HTMLInputElement>(null);
  const localDevice = useApp((store) => store.history.deviceId);
  const peers = useLanSync((store) => store.peers);
  const rowContext = useMemo<RowContext>(
    () => ({
      localDevice,
      deviceName: (id) => peers.find((peer) => peer.id === id)?.name ?? 'another device',
      tz: localTz,
      morning,
    }),
    [localDevice, peers, localTz, morning],
  );
  const [selected, setSelected] = useState<Selection | null>(null);
  /** The row to focus in the view a zoom climbed out to. */
  const [treeFocus, setTreeFocus] = useState<Selection | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** After a quest is ticked done: its unfinished earlier acts, offered in one bulk mark. */
  const [closure, setClosure] = useState<{
    gameId: string;
    questId: string;
    title: string;
    missing: { id: string; title: string; version: string | null }[];
  } | null>(null);
  const [closureShown, setClosureShown] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const handledFocus = useRef<string | null>(null);
  const wide = useMediaQuery('(min-width: 900px)');
  const phone = useMediaQuery('(max-width: 767px)');
  const [filtersOpen, setFiltersOpen] = useState(false);
  const activeFilterCount =
    Number(hideDone) + Number(newOnly) + Number(achMode !== 'missable') + Number(lane !== 'all');
  const filtering = Boolean(search) || hideDone || newOnly || achMode === 'only';
  const hosted = onOpenDrawer !== undefined;
  const openDrawer = () => {
    if (!scopedGame) return;
    if (onOpenDrawer) onOpenDrawer(scopedGame.id);
    else setDrawerOpen(true);
  };
  useDrawerShortcut(openDrawer, Boolean(scopedGame) && !hosted);

  const catalogs = useQuestCatalogs(games.map(presetKeyOf));
  const catalogOf = useCallback(
    (gameId: string): readonly CatalogQuest[] | undefined => {
      const game = games.find((item) => item.id === gameId);
      const key = game ? presetKeyOf(game) : null;
      return key ? catalogs[key]?.quests : undefined;
    },
    [games, catalogs],
  );
  const trees = useMemo(() => {
    const out = new Map<string, GameTree>();
    for (const game of games) {
      const presetKey = presetKeyOf(game);
      out.set(
        game.id,
        buildGameTree({
          gameId: game.id,
          presetKey,
          state: { events, questMarks, customQuests, notes },
          catalog: presetKey ? catalogs[presetKey]?.quests : null,
          feed: FEED,
          now,
          showMiliastra: miliastra,
        }),
      );
    }
    return out;
  }, [games, catalogs, events, questMarks, customQuests, notes, now, miliastra]);
  const linkIndexes = useMemo(
    () =>
      new Map(
        games.map((game) => {
          const key = presetKeyOf(game);
          return [
            game.id,
            getLinkIndex(key, remoteFeedRevision, SEED_EVENTS, key ? catalogs[key]?.quests : undefined),
          ] as const;
        }),
      ),
    [games, remoteFeedRevision, catalogs],
  );
  const gameViews = useMemo(() => {
    const out = new Map<string, GameView>();
    if (preset !== 'all') return out;
    for (const game of games) {
      out.set(
        game.id,
        buildGameView({
          game,
          tree: trees.get(game.id)!,
          linkIndex: linkIndexes.get(game.id),
          expanded: expanded[game.id] ?? EMPTY,
          zoomRef: zoom[game.id] ?? null,
          lane,
          search,
          hideDone,
          newOnly,
          achMode,
          filtering,
          now,
          rowContext,
          customQuests,
        }),
      );
    }
    return out;
  }, [
    preset,
    games,
    trees,
    linkIndexes,
    expanded,
    zoom,
    lane,
    search,
    hideDone,
    newOnly,
    achMode,
    filtering,
    now,
    rowContext,
    customQuests,
  ]);
  const nothingMatches =
    filtering &&
    gameViews.size > 0 &&
    [...gameViews.values()].every((view) => !view.zoomed && view.lanes.every((item) => item.rows.length === 0));
  const hasGenshin = games.some((game) => presetKeyOf(game) === 'genshin');
  const laneOptions: { value: LaneFilter; label: string }[] = [
    { value: 'all', label: 'All' },
    { value: 'story', label: 'Story' },
    { value: 'events', label: 'This patch' },
    { value: 'endgame', label: 'Endgame' },
    ...(hasGenshin ? [{ value: 'miliastra' as const, label: 'Miliastra' }] : []),
  ];
  const chooseLane = (next: LaneFilter) => {
    setView({ lane: next });
    // Miliastra is opt-in: asking for its lane turns it on.
    if (next === 'miliastra') setMiliastra(true);
  };
  const clearFilters = () => {
    setQuery('');
    setView({ lane: 'all', hideDone: false, newOnly: false, achMode: 'missable' });
    searchRef.current?.focus();
  };

  // "/" goes to the search, from anywhere on the tree that is not already a field or a dialog.
  useEffect(() => {
    if (preset !== 'all') return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== '/' || event.ctrlKey || event.metaKey || event.altKey || event.defaultPrevented) return;
      if (isTypingIn(event.target) || document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      const field = searchRef.current;
      if (!field) return;
      event.preventDefault();
      field.focus();
      field.select();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [preset]);

  /** Opens a node's branch and selects it, which scrolls the tree to it; false when no tree in scope holds it. */
  const reveal = useCallback(
    (ref: string): boolean => {
      for (const [gameId, tree] of trees) {
        const node = tree.nodesByRef.get(ref);
        if (!node) continue;
        const branch = new Set<string>();
        for (let at = node.parentRef; at; at = tree.nodesByRef.get(at)?.parentRef ?? null) branch.add(at);
        const finished = node.status === 'done' || node.status === 'skipped';
        setView((current) => ({
          expanded: { ...current.expanded, [gameId]: new Set([...(current.expanded[gameId] ?? []), ...branch]) },
          zoom: { ...current.zoom, [gameId]: null },
          lane: 'all',
          newOnly: false,
          achMode: current.achMode === 'only' ? 'missable' : current.achMode,
          // A finished row would stay hidden behind "Hide done".
          ...(finished ? { hideDone: false } : {}),
        }));
        setQuery('');
        setSelected({ gameId, ref });
        return true;
      }
      return false;
    },
    [trees, setView],
  );
  const jumpTo = useCallback(
    (ref: string) => {
      if (preset !== 'all') setPreset('all');
      if (!reveal(ref)) setNotice('That item is not in this view.');
    },
    [preset, setPreset, reveal],
  );

  // Sent here for one row (from the Calendar or Today): open its branch and select it.
  useEffect(() => {
    if (!focusRef) {
      handledFocus.current = null;
      return;
    }
    if (handledFocus.current === focusRef) return;
    if (reveal(focusRef)) {
      handledFocus.current = focusRef;
      onFocusHandled?.();
      return;
    }
    if (!miliastra && events.some((ev) => !ev.deleted && ev.category === 'miliastra' && eventRef(ev) === focusRef)) {
      setMiliastra(true);
      return;
    }
    // A catalog still loading may hold it; anything else is gone and is let go.
    const waiting = games.some((game) => {
      const key = presetKeyOf(game);
      return key != null && !catalogs[key];
    });
    if (!waiting) {
      handledFocus.current = focusRef;
      onFocusHandled?.();
    }
  }, [focusRef, reveal, games, catalogs, miliastra, setMiliastra, events, onFocusHandled]);

  const tick = useCallback(
    async (gameId: string, ref: string) => {
      const tree = trees.get(gameId);
      const node = tree?.nodesByRef.get(ref);
      if (!tree || !node?.checkable) return;
      const next = node.status === 'done' || node.status === 'skipped' ? null : 'done';
      const plan = planNodeTick(tree, useApp.getState().state, gameId, ref, next);
      if (!plan.action) {
        if (plan.toastText) setNotice(plan.toastText);
        return;
      }
      if (plan.requiresConfirm) {
        const ok = await confirmDialog({
          title: `Reopen ${node.title}?`,
          description: `${plan.fanOutCount} other items stay ticked, each with its own mark.`,
          confirmLabel: 'Reopen',
        });
        if (!ok) return;
      }
      const undo = useApp.getState().dispatchAction(plan.action);
      if (undo && plan.fanOutCount > 0 && plan.toastText)
        useUI.getState().showUndo(plan.toastText, () => useApp.getState().dispatchAction(undo));
      // A catalog quest ticked done: offer its unfinished earlier acts, without stopping the tick.
      const catalog = next === 'done' && node.kind === 'quest' ? catalogOf(gameId) : undefined;
      if (undo && catalog) {
        const earlier = planRequiresClosure(catalog, useApp.getState().state.questMarks, gameId, ref);
        setClosure(
          earlier.missing.length ? { gameId, questId: ref, title: node.title, missing: earlier.missing } : null,
        );
        setClosureShown(false);
      }
    },
    [trees, catalogOf],
  );
  const markClosure = () => {
    if (!closure) return;
    const catalog = catalogOf(closure.gameId);
    // Read again at the press: something may have been ticked since the offer.
    const plan = catalog
      ? planRequiresClosure(catalog, useApp.getState().state.questMarks, closure.gameId, closure.questId)
      : null;
    if (plan) dispatchBulk(plan.action, `Marked ${plural(plan.missing.length, 'earlier act', 'earlier acts')} done`);
    setClosure(null);
  };

  const tickRow = useCallback((gameId: string, ref: string) => void tick(gameId, ref), [tick]);
  const toggle = useCallback(
    (gameId: string, ref: string) =>
      setView((current) => {
        const set = new Set(current.expanded[gameId] ?? []);
        if (set.has(ref)) set.delete(ref);
        else set.add(ref);
        return { expanded: { ...current.expanded, [gameId]: set } };
      }),
    [setView],
  );
  const zoomTo = useCallback(
    (gameId: string, ref: string | null, focus?: string) => {
      const tree = trees.get(gameId);
      // Climbing out lands on the branch just left: open the way to it so it is there to focus.
      // A lane is a section, not a row, so leaving one lands on its first row.
      const left = focus ? tree?.nodesByRef.get(focus) : undefined;
      if (left?.kind === 'lane') focus = left.children[0]?.ref;
      const branch = new Set<string>();
      if (focus && tree)
        for (let at = tree.nodesByRef.get(focus)?.parentRef; at; at = tree.nodesByRef.get(at)?.parentRef ?? null)
          branch.add(at);
      setView((current) => ({
        zoom: { ...current.zoom, [gameId]: ref },
        ...(branch.size
          ? { expanded: { ...current.expanded, [gameId]: new Set([...(current.expanded[gameId] ?? []), ...branch]) } }
          : {}),
      }));
      setTreeFocus(focus ? { gameId, ref: focus } : null);
    },
    [trees, setView],
  );
  const clearTreeFocus = useCallback(() => setTreeFocus(null), []);
  const select = useCallback((gameId: string, ref: string) => setSelected({ gameId, ref }), []);

  /** The details of one row, or null when it is gone. */
  const peekFor = (sel: Selection | null) => {
    if (!sel) return null;
    const tree = trees.get(sel.gameId);
    const node = tree?.nodesByRef.get(sel.ref);
    const note = sel.ref.startsWith('note:')
      ? notes.find((item) => item.id === sel.ref.slice(5) && !item.deleted)
      : undefined;
    if (!node && !note) return null;
    const quest =
      node && (node.kind === 'custom' || node.kind === 'group')
        ? customQuests.find((item) => `my:${item.id}` === node.ref && !item.deleted)
        : undefined;
    const game = roster.find((item) => item.id === sel.gameId);
    const presetKey = game ? presetKeyOf(game) : null;
    return (
      <BacklogPeek
        game={game}
        presetKey={presetKey}
        linkIndex={getLinkIndex(
          presetKey,
          remoteFeedRevision,
          SEED_EVENTS,
          presetKey ? catalogs[presetKey]?.quests : undefined,
        )}
        tree={tree}
        node={node}
        note={note}
        quest={quest}
        events={events}
        now={now}
        onJump={jumpTo}
        onTick={() => void tick(sel.gameId, sel.ref)}
        onZoom={
          node && node.children.length > 0
            ? () => {
                setPreset('all');
                setView((current) => ({ zoom: { ...current.zoom, [sel.gameId]: node.ref } }));
                if (!wide) setSelected(null);
              }
            : undefined
        }
      />
    );
  };
  const peek = peekFor(selected);
  // The sheet keeps the last row it showed while it slides away, so it leaves with its words.
  const [sheetSelection, setSheetSelection] = useState<Selection | null>(null);
  if (selected && selected !== sheetSelection) setSheetSelection(selected);
  const sheetShown = selected ?? sheetSelection;
  const sheetPeek = selected ? peek : peekFor(sheetSelection);
  const sheetNode = sheetShown ? trees.get(sheetShown.gameId)?.nodesByRef.get(sheetShown.ref) : undefined;

  // A new view slides in from the side of its tab.
  const presetIndex = BACKLOG_PRESETS.findIndex((item) => item.value === preset);
  const [entered, setEntered] = useState<{ preset: BacklogPreset; direction: 0 | 1 | -1 }>({ preset, direction: 0 });
  if (entered.preset !== preset) {
    const before = BACKLOG_PRESETS.findIndex((item) => item.value === entered.preset);
    setEntered({ preset, direction: presetIndex >= before ? 1 : -1 });
  }

  const body =
    preset === 'all' ? (
      nothingMatches ? (
        <div className="backlog-nomatch" role="status">
          <p>{search ? `Nothing matches “${search}”` : 'Nothing matches these filters'}</p>
          <Btn size="sm" onClick={clearFilters}>
            Clear
          </Btn>
        </div>
      ) : (
        games.map((game) => {
          const presetKey = presetKeyOf(game);
          return (
            <GameTreeView
              key={game.id}
              game={game}
              tree={trees.get(game.id)!}
              view={gameViews.get(game.id)!}
              presetKey={presetKey}
              catalog={presetKey ? catalogs[presetKey]?.quests : undefined}
              color={inkOf(game)}
              showName={!scopedGame}
              customQuests={customQuests}
              onJumpRef={jumpTo}
              now={now}
              onTick={tickRow}
              onToggle={toggle}
              onZoom={zoomTo}
              onOpen={select}
              selectedRef={selected?.gameId === game.id ? selected.ref : null}
              focusRef={treeFocus?.gameId === game.id ? treeFocus.ref : null}
              onFocusHandled={clearTreeFocus}
            />
          );
        })
      )
    ) : preset === 'achievements' ? (
      <Suspense
        fallback={
          <div className="backlog-skeleton" role="status" aria-label="Loading achievements">
            <span />
            <span />
            <span />
          </div>
        }
      >
        <AchievementsView
          games={games}
          scopedGame={scopedGame}
          now={now}
          onOpenImport={() => useUI.getState().openSettings('data')}
        />
      </Suspense>
    ) : preset === 'notes' ? (
      <LooseNotes games={games} trees={trees} notes={notes} scopedGame={scopedGame} now={now} />
    ) : (
      <DeadlineList
        mode={preset}
        games={games}
        events={events}
        now={now}
        inkOf={inkOf}
        onOpen={select}
        refOf={(event) => {
          const tree = trees.get(event.gameId);
          for (const node of tree?.nodesByRef.values() ?? []) if (node.eventId === event.id) return node.ref;
          return `ev:id:${event.id}`;
        }}
      />
    );

  const achSelect = (className?: string) => (
    <Select
      aria-label="Tree achievements"
      className={className}
      value={achMode}
      onChange={(event) => setView({ achMode: event.target.value as TreeAchMode })}
    >
      <option value="missable">Missable</option>
      <option value="all">All</option>
      <option value="only">Only</option>
      <option value="off">Off</option>
    </Select>
  );
  const filterToggles = (
    <>
      <Btn
        kind="quiet"
        size="md"
        className="backlog-filter"
        aria-pressed={hideDone}
        onClick={() => setView((current) => ({ hideDone: !current.hideDone }))}
      >
        Hide done
      </Btn>
      <Btn
        kind="quiet"
        size="md"
        className="backlog-filter"
        aria-pressed={newOnly}
        onClick={() => setView((current) => ({ newOnly: !current.newOnly }))}
      >
        New this patch
      </Btn>
    </>
  );

  return (
    <Page className="backlog" data-preset={preset}>
      <PageBar className="backlog-bar">
        <PageTitle>Backlog</PageTitle>
        <PageBarEnd>
          <GameScopeChip value={scopedGame?.id ?? null} onChange={setScope} now={now} />
        </PageBarEnd>
        <PageBarViews>
          <Segmented
            ariaLabel="Backlog view"
            layout={phone ? 'scroll' : 'fit'}
            options={BACKLOG_PRESETS}
            value={preset}
            onChange={setPreset}
          />
        </PageBarViews>
      </PageBar>
      {scopedGame && (
        <>
          <GameStrip gameId={scopedGame.id} now={now} onOpenDrawer={openDrawer} onSwitchAccount={setScope} />
          {!hosted && (
            <GameDrawer gameId={scopedGame.id} open={drawerOpen} onClose={() => setDrawerOpen(false)} now={now} />
          )}
        </>
      )}
      {preset === 'all' &&
        (phone ? (
          <div className="backlog-phone-tools" role="region" aria-label="Backlog filters">
            <SearchInput
              ref={searchRef}
              containerClassName="backlog-phone-search"
              placeholder="Search backlog"
              aria-label="Search the backlog"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            <Btn
              size="sm"
              className="backlog-phone-filter-btn"
              aria-expanded={filtersOpen}
              onClick={() => setFiltersOpen(true)}
            >
              Filters{activeFilterCount > 0 ? ` · ${activeFilterCount}` : ''}
            </Btn>
            <Sheet open={filtersOpen} onClose={() => setFiltersOpen(false)} title="Backlog filters">
              <div className="backlog-filter-sheet">
                <div className="backlog-catchup-step">
                  <span className="backlog-catchup-label" aria-hidden>
                    Lane
                  </span>
                  <Select
                    aria-label="Lanes"
                    value={lane}
                    onChange={(event) => chooseLane(event.target.value as LaneFilter)}
                  >
                    {laneOptions.map((opt) => (
                      <option key={opt.value} value={opt.value}>
                        {opt.label}
                      </option>
                    ))}
                  </Select>
                </div>
                <div className="backlog-filter-toggles">{filterToggles}</div>
                <div className="backlog-catchup-step">
                  <span className="backlog-catchup-label" aria-hidden>
                    Achievements
                  </span>
                  {achSelect()}
                </div>
              </div>
            </Sheet>
          </div>
        ) : (
          <Toolbar
            label="Backlog filters"
            sticky
            className="backlog-toolbar"
            filters={<Segmented ariaLabel="Lanes" options={laneOptions} value={lane} onChange={chooseLane} />}
            trailing={
              <>
                <SearchInput
                  ref={searchRef}
                  containerClassName="backlog-search"
                  placeholder="Search the backlog"
                  aria-label="Search the backlog"
                  aria-keyshortcuts="/"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
                {filterToggles}
                {achSelect('backlog-ach-select')}
              </>
            }
          />
        ))}
      <div className="backlog-panes" data-wide={(wide && preset !== 'achievements') || undefined}>
        <div className="backlog-main">
          {closure && preset === 'all' && (
            <section className="backlog-prompt" aria-label="Earlier acts" data-closure={closure.questId}>
              <p>
                {closure.title} comes after {plural(closure.missing.length, 'act', 'acts')} not marked done.
              </p>
              <div className="backlog-peek-actions">
                <Btn size="sm" aria-expanded={closureShown} onClick={() => setClosureShown((shown) => !shown)}>
                  {closureShown ? 'Hide' : 'Show'}
                </Btn>
                <Btn size="sm" kind="primary" onClick={markClosure}>
                  Mark {plural(closure.missing.length, 'earlier act', 'earlier acts')}
                </Btn>
                <Btn size="sm" onClick={() => setClosure(null)}>
                  Not now
                </Btn>
              </div>
              {closureShown && (
                <ul className="backlog-prompt-list" aria-label="Earlier acts not marked done">
                  {closure.missing.map((quest) => (
                    <li key={quest.id}>
                      {quest.title}
                      {quest.version && <span className="numeral"> · v{quest.version}</span>}
                    </li>
                  ))}
                </ul>
              )}
            </section>
          )}
          <div key={preset} className="backlog-body" data-direction={entered.direction || undefined}>
            {body}
          </div>
        </div>
        {wide && preset !== 'achievements' && (
          <aside className="backlog-peek" aria-label="Details">
            {peek ?? <p className="backlog-empty">Choose a row to see its details.</p>}
          </aside>
        )}
      </div>
      {!wide && preset !== 'achievements' && (
        <Sheet open={Boolean(peek)} onClose={() => setSelected(null)} title={sheetNode?.title ?? 'Note'}>
          {sheetPeek}
        </Sheet>
      )}
      <Toast open={notice != null} id={notice ?? undefined} onDismiss={() => setNotice(null)}>
        {notice}
      </Toast>
    </Page>
  );
}

const EMPTY: ReadonlySet<string> = new Set();

/** One game's lanes, each a section with its own windowed list. */
function GameTreeView({
  game,
  tree,
  view,
  presetKey = null,
  catalog,
  color,
  showName,
  customQuests,
  onJumpRef,
  now,
  onTick,
  onToggle,
  onZoom,
  onOpen,
  selectedRef,
  focusRef,
  onFocusHandled,
}: {
  game: Game;
  tree: GameTree;
  view: GameView;
  presetKey?: string | null;
  /** The game's quest catalog, once loaded: catch-up and the first-run card need it. */
  catalog?: readonly CatalogQuest[];
  /** The game's ink on this ground, for its ticks. */
  color: string;
  showName: boolean;
  customQuests: readonly CustomQuest[];
  onJumpRef?: (ref: string) => void;
  now: number;
  onTick: (gameId: string, ref: string) => void;
  onToggle: (gameId: string, ref: string) => void;
  onZoom: (gameId: string, ref: string | null, focusRef?: string) => void;
  onOpen: (gameId: string, ref: string) => void;
  selectedRef?: string | null;
  focusRef?: string | null;
  onFocusHandled?: () => void;
}) {
  const gameId = game.id;
  const questMarks = useApp((store) => store.state.questMarks);
  const dismissed = useUI((ui) => ui.storyCatchUpDismissed[gameId] === true);
  const hasCatalog = Boolean(catalog?.length);
  // First run on a tree game: nothing of its story marked yet, and the card not skipped.
  const firstRun = useMemo(
    () => isAchievementGame(presetKey) && hasCatalog && !dismissed && !storyHasAnyMark(catalog!, questMarks, gameId),
    [presetKey, hasCatalog, catalog, dismissed, questMarks, gameId],
  );
  const activeNow = tree.activeNow.map((item) => ({
    id: item.ref,
    label: item.title,
    detail: item.end > now ? `ends in ${fmtDur(item.end - now)}` : undefined,
  }));
  // Stable across renders that change nothing of this game, so unchanged rows skip their render.
  const handleTick = useCallback((row: TreeListRow) => onTick(gameId, row.ref), [onTick, gameId]);
  const handleToggle = useCallback((row: TreeListRow) => onToggle(gameId, row.ref), [onToggle, gameId]);
  const handleZoom = useCallback((ref: string | null, focus?: string) => onZoom(gameId, ref, focus), [onZoom, gameId]);
  const handleOpen = useCallback((row: TreeListRow) => onOpen(gameId, row.ref), [onOpen, gameId]);
  const getRowMenu = useCallback(
    (row: TreeListRow): ContextMenuEntry[] | null => {
      const node = tree.nodesByRef.get(row.ref);
      if (!node) return null;
      const markState = (state: 'partial' | 'skipped') => {
        const undo = useApp.getState().dispatchAction({ kind: 'track.mark', gameId, ref: row.ref, state });
        if (undo)
          useUI
            .getState()
            .showUndo(`${node.title} ${state === 'partial' ? 'marked partial' : 'skipped'}`, () =>
              useApp.getState().dispatchAction(undo),
            );
      };
      const items: ContextMenuEntry[] = [];
      if (node.checkable) {
        items.push({
          id: 'tick',
          label: row.status === 'done' || row.status === 'skipped' ? 'Reopen' : 'Mark done',
          onSelect: () => onTick(gameId, row.ref),
        });
      }
      if (node.kind !== 'lane' && node.kind !== 'event' && (node.checkable || row.derived === 'quest')) {
        if (row.status !== 'partial') {
          items.push({ id: 'partial', label: 'Mark partial', onSelect: () => markState('partial') });
        }
        if (row.status !== 'skipped') {
          items.push({ id: 'skip', label: 'Skip', onSelect: () => markState('skipped') });
        }
      }
      if (row.hasChildren) {
        items.push(
          { id: 'expand', label: row.expanded ? 'Collapse' : 'Expand', onSelect: () => onToggle(gameId, row.ref) },
          { id: 'zoom', label: 'Zoom in', onSelect: () => onZoom(gameId, row.ref) },
        );
      }
      if (node.kind !== 'lane') {
        items.push({ id: 'details', label: 'Open details', onSelect: () => onOpen(gameId, row.ref) });
      }
      if (row.lockedBy?.[0]) {
        const lock = row.lockedBy[0];
        items.push({ id: 'lock', label: `Go to ${lock.title}`, onSelect: () => onJumpRef?.(lock.ref) });
      }
      if (row.related?.[0]) {
        const rel = row.related[0];
        items.push({
          id: 'related',
          label: `Open related ${rel.kind === 'event' ? 'event' : 'quest'}`,
          onSelect: () => onJumpRef?.(rel.ref),
        });
      }
      if (row.ref.startsWith('my:')) {
        const quest = customQuests.find((q) => `my:${q.id}` === row.ref && !q.deleted);
        if (quest) {
          items.push({ kind: 'separator', id: 'sep-custom' });
          if (quest.parentRef || tree.looseEnds.includes(node)) {
            items.push({ id: 'story', label: 'Move to Story', onSelect: () => moveToStory([row.ref]) });
          }
          items.push({
            id: 'delete',
            label: 'Delete',
            tone: 'danger',
            onSelect: () => withUndo(`Deleted ${node.title}`, () => useApp.getState().deleteCustomQuest(quest.id)),
          });
        }
      }
      return items.length ? items : null;
    },
    [tree, customQuests, gameId, onTick, onToggle, onZoom, onOpen, onJumpRef],
  );
  const handlers = {
    onTick: handleTick,
    onToggleExpand: handleToggle,
    onZoom: handleZoom,
    onOpen: handleOpen,
    onJumpRef,
    selectedRef,
    focusRef,
    onFocusHandled,
    getRowMenu,
    color,
  };
  const sections = view.zoomed
    ? [
        <TreeList
          key="zoom"
          label={`${view.zoomed.title} in ${game.name}`}
          rows={view.zoomed.rows}
          breadcrumbs={view.zoomed.crumbs}
          {...handlers}
        />,
      ]
    : view.lanes.map(({ lane: item, rows, open }) => {
        const chips = item.lane === 'events' ? activeNow : [];
        const action =
          item.lane === 'story' ? (
            <div className="backlog-lane-actions">
              {hasCatalog && <CatchUp game={game} catalog={catalog!} />}
              <QuickAdd
                label={`Add to Story in ${game.name}`}
                buttonLabel="+ Add"
                placeholder="Quest or task title"
                onAdd={(title) => addCustomNode(gameId, title)}
              />
            </div>
          ) : item.lane === 'events' ? (
            <Btn size="sm" onClick={() => useUI.getState().openSheet({ kind: 'event', gameId })}>
              + Event
            </Btn>
          ) : undefined;
        if (!rows.length && !chips.length && !action) return null;
        return (
          <Section
            key={item.ref}
            level={showName ? 3 : 2}
            title={item.title}
            count={open}
            className="backlog-lane"
            action={action}
          >
            {item.lane === 'story' && firstRun && <StoryStartCard game={game} catalog={catalog!} />}
            <TreeList label={`${item.title} in ${game.name}`} rows={rows} activeNow={chips} {...handlers} />
          </Section>
        );
      });
  const loose = view.loose.length > 0 && (
    <Section
      level={showName ? 3 : 2}
      title="Loose ends"
      count={tree.looseEnds.length}
      collapsible
      defaultOpen={false}
      action={
        <Btn size="sm" onClick={() => moveToStory(tree.looseEnds.map((node) => node.ref))}>
          Move all to Story
        </Btn>
      }
    >
      <TreeList label={`Loose ends in ${game.name}`} rows={view.loose} {...handlers} />
    </Section>
  );
  const content = (
    <>
      {sections}
      {loose}
    </>
  );
  return showName ? (
    <Section title={game.name} className="backlog-game">
      {content}
    </Section>
  ) : (
    <div className="backlog-game">{content}</div>
  );
}

function DeadlineRow({
  event,
  game,
  color,
  showGame,
  now,
  tz,
  morning,
  leaving,
  onOpen,
  onToggleDone,
  onEdit,
}: {
  event: GameEvent;
  game: Game;
  color: string;
  showGame: boolean;
  now: number;
  tz: string;
  morning: number;
  /** Ticked a moment ago: fading out once its check lands. */
  leaving: boolean;
  onOpen: () => void;
  onToggleDone: () => void;
  onEdit: () => void;
}) {
  // A small-hours end counts down to the night before, the last chance to play it.
  const end = shownEnd(event.end, now, tz, morning);
  const left = Math.max(0, end - now);
  const menu = useContextMenu<HTMLDivElement>(() => ({
    label: event.name,
    items: [
      { id: 'done', label: event.done ? 'Reopen' : 'Mark done', onSelect: onToggleDone },
      { id: 'pin', label: event.pinned ? 'Unpin' : 'Pin', onSelect: () => togglePinned(event) },
      { id: 'details', label: 'Open details', onSelect: onOpen },
      { id: 'edit', label: 'Edit event', onSelect: onEdit },
    ],
  }));
  return (
    <div role="listitem" className="backlog-deadline" data-leaving={leaving || undefined} inert={leaving || undefined}>
      <Row
        data-event-id={event.id}
        title={event.name}
        meta={showGame ? game.name : undefined}
        onActivate={onOpen}
        {...menu}
        leading={
          <button type="button" className="backlog-tick" aria-label={`Mark ${event.name} done`} onClick={onToggleDone}>
            <Tick
              color={color}
              checked={leaving}
              fraction={!leaving && event.partsDone ? 0.5 : undefined}
              checkEnter="auto"
            />
          </button>
        }
        trailing={
          <Pill variant={deadline(left)?.tone ?? 'neutral'}>
            {end < event.end && <NightMark at={event.end} tz={tz} />}
            {fmtDur(left)}
          </Pill>
        }
      />
    </div>
  );
}

/** Open timed events: the next 14 days by deadline ('ending-soon') or grouped by play day ('deadline'). */
function DeadlineList({
  mode,
  games,
  events,
  now,
  inkOf,
  onOpen,
  refOf,
}: {
  mode: 'ending-soon' | 'deadline';
  games: readonly Game[];
  events: readonly GameEvent[];
  now: number;
  inkOf: (game: Game) => string;
  onOpen: (gameId: string, ref: string) => void;
  refOf: (event: GameEvent) => string;
}) {
  const toggleEventDone = useApp((store) => store.toggleEventDone);
  const settings = useApp((store) => store.state.settings);
  const localTz = settings.localTz;
  const morning = morningOf(settings);
  const listRef = useRef<HTMLDivElement>(null);
  /** Rows ticked a moment ago, still drawn while they leave. */
  const [leaving, setLeaving] = useState<ReadonlySet<string>>(EMPTY);
  const timers = useRef(new Map<string, number>());
  useEffect(() => {
    const pending = timers.current;
    return () => pending.forEach((timer) => window.clearTimeout(timer));
  }, []);
  const settle = useCallback((id: string) => {
    window.clearTimeout(timers.current.get(id));
    timers.current.delete(id);
    setLeaving((current) => {
      if (!current.has(id)) return current;
      const next = new Set(current);
      next.delete(id);
      return next;
    });
  }, []);
  // Undo during the beat brings the row back: its timer and its fade go with it.
  useEffect(() => {
    for (const id of leaving) if (events.find((event) => event.id === id)?.done !== true) settle(id);
  }, [events, leaving, settle]);
  const complete = (event: GameEvent) => {
    // Focus leaves the row before it fades: the next tick, else the one before, else the list.
    const list = listRef.current;
    const row = list?.querySelector<HTMLElement>(`[data-event-id="${CSS.escape(event.id)}"]`);
    if (list && row?.contains(document.activeElement)) {
      const ticks = [...list.querySelectorAll<HTMLElement>('.backlog-deadline:not([data-leaving]) .backlog-tick')];
      const at = ticks.findIndex((tick) => row.contains(tick));
      (ticks[at + 1] ?? ticks[at - 1] ?? list).focus({ preventScroll: true });
    }
    withUndo(`${event.name} done`, () => toggleEventDone(event.id));
    if (prefersReducedMotion()) return;
    window.clearTimeout(timers.current.get(event.id));
    setLeaving((current) => new Set(current).add(event.id));
    timers.current.set(
      event.id,
      window.setTimeout(() => settle(event.id), (duration[1] + duration[2]) * 1000 + 40),
    );
  };
  const byId = new Map(games.map((game) => [game.id, game]));
  const open = events
    .filter(
      (event) =>
        !event.deleted &&
        byId.has(event.gameId) &&
        !NOT_TODO.has(event.type) &&
        (event.done !== true || leaving.has(event.id)) &&
        event.end > now &&
        (mode === 'deadline' || (event.start <= now && event.end - now <= ENDING_SOON_MS)),
    )
    .sort((a, b) => a.end - b.end || a.name.localeCompare(b.name));
  if (!open.length)
    return (
      <p className="backlog-empty">
        {mode === 'ending-soon' ? 'Nothing ends in the next 14 days.' : 'No open deadlines.'}
      </p>
    );
  const row = (event: GameEvent) => {
    const game = byId.get(event.gameId)!;
    return (
      <DeadlineRow
        key={event.id}
        event={event}
        game={game}
        color={inkOf(game)}
        showGame={games.length > 1}
        now={now}
        tz={localTz}
        morning={morning}
        leaving={leaving.has(event.id)}
        onOpen={() => onOpen(event.gameId, refOf(event))}
        onToggleDone={() => complete(event)}
        onEdit={() => useUI.getState().openSheet({ kind: 'event', gameId: event.gameId, eventId: event.id })}
      />
    );
  };
  if (mode === 'ending-soon')
    return (
      <div ref={listRef} tabIndex={-1} role="list" aria-label="Ending soon" className="backlog-deadlines">
        {open.map(row)}
      </div>
    );
  // Grouped by the last day it can be played: a 04:00 end belongs to the night before.
  const days = new Map<string, GameEvent[]>();
  for (const event of open) {
    const day = lastPlayDay(event.end, now, localTz, morning).toISODate()!;
    days.set(day, [...(days.get(day) ?? []), event]);
  }
  return (
    <div ref={listRef} tabIndex={-1} className="backlog-deadlines">
      {[...days].map(([day, list]) => {
        const label = DateTime.fromISO(day, { zone: localTz }).toLocaleString({
          weekday: 'short',
          day: 'numeric',
          month: 'short',
        });
        return (
          <Section key={day} level={2} title={label} count={list.length} className="backlog-day">
            <div role="list" aria-label={label}>
              {list.map(row)}
            </div>
          </Section>
        );
      })}
    </div>
  );
}

/**
 * Notes that hang on no node of the games in scope, and general notes on the
 * full view: written, edited and moved in place, as on the old Notes page.
 * Notes on a quest or event show on its row and in its details.
 */
function LooseNotes({
  games,
  trees,
  notes,
  scopedGame,
  now,
}: {
  games: readonly Game[];
  trees: ReadonlyMap<string, GameTree>;
  notes: readonly Note[];
  scopedGame?: Game;
  now: number;
}) {
  const saveNote = useApp((store) => store.saveNote);
  const allGames = useApp((store) => store.state.games);
  const identity = useIdentityColors(allGames);
  const compact = useUI((ui) => ui.notesView.density === 'compact');
  const [editing, setEditing] = useState<string | null>(null);
  const tinted = useMemo(
    () => rosterGames(allGames).map((game) => ({ ...game, ...(identity[game.id] ?? {}) })),
    [allGames, identity],
  );
  const gameOf = (id: string | null | undefined) => (id ? tinted.find((game) => game.id === id) : undefined);
  const general = scopedGame ? [] : notes.filter((note) => !note.deleted && note.gameId == null);
  const loose = games.flatMap((game) => trees.get(game.id)?.unattachedNotes ?? []);
  // A note being written stays put even once it is given a node.
  const writing = editing ? notes.find((note) => note.id === editing && !note.deleted) : undefined;
  const shown = [...general, ...loose];
  if (writing && !shown.includes(writing)) shown.unshift(writing);
  const newNote = () => setEditing(saveNote({ gameId: scopedGame?.id ?? null }));
  return (
    <>
      <Toolbar
        label="Notes"
        trailing={
          <Btn size="sm" kind="primary" onClick={newNote}>
            New note
          </Btn>
        }
      />
      {shown.length === 0 ? (
        <p className="backlog-empty">No loose notes. Notes on a quest or event show on its row.</p>
      ) : (
        <NoteColumns
          label="Loose notes"
          min={compact ? 240 : 288}
          frozen={editing !== null}
          releaseKey={shown
            .filter((note) => note.pinned)
            .map((note) => note.id)
            .join(',')}
          items={shown.map((note) => ({
            key: note.id,
            node: (
              <NoteCard
                note={note}
                game={gameOf(note.gameId)}
                games={tinted}
                now={now}
                showGame={!scopedGame}
                compact={compact}
                editing={editing === note.id}
                onEditing={(on) => setEditing(on ? note.id : null)}
              />
            ),
          }))}
        />
      )}
    </>
  );
}

// ── Authoring ─────────────────────────────────────────────────────────────

/** A quest or group of the player's own: under `parent`, or in the Story lane's "My quests". */
function addCustomNode(gameId: string, title: string, parent?: TreeNode, nodeKind: 'task' | 'group' = 'task'): string {
  return withUndo(`Added ${title}`, () =>
    useApp.getState().saveCustomQuest({
      gameId,
      title,
      kind: 'side',
      ...(nodeKind === 'group' ? { nodeKind } : {}),
      ...(parent ? { parentRef: parent.ref, parentTitle: parent.title } : {}),
    }),
  );
}

function addAttachedNote(gameId: string, title: string, node: TreeNode): string {
  return withUndo('Added note', () => useApp.getState().saveNote({ gameId, title, body: '', attachRef: node.ref }));
}

/** The player's own quest rows behind these refs, with where they hang cleared or replaced, in one change. */
function moveCustom(refs: readonly string[], parent: TreeNode | null, text: string): void {
  const ids = new Set(refs.filter((ref) => ref.startsWith('my:')).map((ref) => ref.slice(3)));
  if (!ids.size) return;
  withUndo(text, () =>
    useApp.getState().mutate((state) => ({
      ...state,
      customQuests: state.customQuests.map((quest) => {
        if (!ids.has(quest.id) || quest.deleted) return quest;
        const next = { ...quest, updatedAt: Date.now() };
        delete next.parentRef;
        delete next.parentTitle;
        return parent ? { ...next, parentRef: parent.ref, parentTitle: parent.title } : next;
      }),
    })),
  );
}

const moveToStory = (refs: readonly string[]) =>
  moveCustom(refs, null, refs.length === 1 ? 'Moved to Story' : `Moved ${refs.length} to Story`);

// ── Catch-up ─────────────────────────────────────────────────────────────

/**
 * A Select inside a Popover draws its list outside the panel, so a press on an
 * option (or Escape to close the list) reads to the Popover as leaving it. While
 * a Select in `panel` is open, the Popover stays.
 */
function useSelectInPopover(setOpen: (open: boolean) => void) {
  const [panel, setPanel] = useState<HTMLDivElement | null>(null);
  const escaping = useRef(false);
  useEffect(() => {
    if (!panel) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape' || !panel.querySelector('[aria-expanded="true"]')) return;
      escaping.current = true;
      window.setTimeout(() => {
        escaping.current = false;
      });
    };
    window.addEventListener('keydown', onKey, true);
    return () => window.removeEventListener('keydown', onKey, true);
  }, [panel]);
  const onOpenChange = (next: boolean) => {
    if (!next && (escaping.current || panel?.querySelector('[aria-expanded="true"]'))) return;
    setOpen(next);
  };
  return { panelRef: setPanel, onOpenChange };
}

/**
 * "Catch up…" on the Story lane: everything before a version, or a whole
 * series or region, each one quest-level mark per quest in one bulk write.
 */
function CatchUp({ game, catalog }: { game: Game; catalog: readonly CatalogQuest[] }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  const { panelRef, onOpenChange } = useSelectInPopover(setOpen);
  const questMarks = useApp((store) => store.state.questMarks);
  const versions = useMemo(() => catalogVersions(catalog), [catalog]);
  const series = useMemo(() => catalogSeries(catalog), [catalog]);
  const regions = useMemo(() => catalogRegions(catalog), [catalog]);
  const [version, setVersion] = useState(() => versions.at(-1) ?? '');
  const [group, setGroup] = useState(() =>
    series[0] ? `series:${series[0]}` : regions[0] ? `region:${regions[0]}` : '',
  );
  const filter = group.startsWith('series:')
    ? { series: group.slice(7) }
    : group.startsWith('region:')
      ? { region: group.slice(7) }
      : {};
  const before = open && version ? planCatchUpBeforeVersion(catalog, questMarks, game.id, version) : null;
  const byGroup = open ? planCatchUpByGroup(catalog, questMarks, game.id, filter) : null;
  const mark = (plan: { quests: unknown[]; action: AppAction | null } | null) => {
    if (!plan?.action) return;
    dispatchBulk(plan.action, `Marked ${plural(plan.quests.length, 'quest', 'quests')} done`);
    setOpen(false);
  };
  const beforeCount = before?.quests.length ?? 0;
  const groupCount = byGroup?.quests.length ?? 0;
  return (
    <Popover
      label={`Catch up ${game.name}`}
      open={open}
      onOpenChange={onOpenChange}
      align="end"
      trigger={(props) => (
        <Btn size="sm" {...props}>
          Catch up…
        </Btn>
      )}
    >
      <div ref={panelRef} className="backlog-catchup">
        {versions.length > 0 && (
          <div className="backlog-catchup-step" role="group" aria-labelledby={`${id}-version`}>
            <label id={`${id}-version`} htmlFor={`${id}-version-select`} className="backlog-catchup-label">
              Everything before version
            </label>
            <div className="backlog-add">
              <Select
                id={`${id}-version-select`}
                aria-labelledby={`${id}-version`}
                className="backlog-select"
                value={version}
                onChange={(event) => setVersion(event.target.value)}
              >
                {versions.map((value) => (
                  <option key={value} value={value}>
                    {value}
                  </option>
                ))}
              </Select>
              <span className="backlog-catchup-count numeral" aria-live="polite">
                {plural(beforeCount, 'unfinished quest', 'unfinished quests')}
              </span>
            </div>
            <Btn size="sm" kind="primary" disabled={!beforeCount} onClick={() => mark(before)}>
              Mark {plural(beforeCount, 'quest', 'quests')}
            </Btn>
          </div>
        )}
        {(series.length > 0 || regions.length > 0) && (
          <div className="backlog-catchup-step" role="group" aria-labelledby={`${id}-group`}>
            <label id={`${id}-group`} htmlFor={`${id}-group-select`} className="backlog-catchup-label">
              By series or region
            </label>
            <div className="backlog-add">
              <Select
                id={`${id}-group-select`}
                aria-labelledby={`${id}-group`}
                className="backlog-select"
                value={group}
                onChange={(event) => setGroup(event.target.value)}
              >
                {series.length > 0 && (
                  <optgroup label="Series">
                    {series.map((name) => (
                      <option key={name} value={`series:${name}`}>
                        {name}
                      </option>
                    ))}
                  </optgroup>
                )}
                {regions.length > 0 && (
                  <optgroup label="Region">
                    {regions.map((name) => (
                      <option key={name} value={`region:${name}`}>
                        {name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </Select>
              <span className="backlog-catchup-count numeral" aria-live="polite">
                {plural(groupCount, 'unfinished quest', 'unfinished quests')}
              </span>
            </div>
            <Btn size="sm" kind="primary" disabled={!groupCount} onClick={() => mark(byGroup)}>
              Mark {plural(groupCount, 'quest', 'quests')}
            </Btn>
          </div>
        )}
      </div>
    </Popover>
  );
}

/**
 * The first-run card on a tree game's Story lane, until something of its
 * story is marked or it is skipped: pick the last act finished, and it and
 * everything it needs are marked done in one write.
 */
function StoryStartCard({ game, catalog }: { game: Game; catalog: readonly CatalogQuest[] }) {
  const id = useId();
  const phone = useMediaQuery('(max-width: 767px)');
  const acts = useMemo(() => catalog.filter((quest) => quest.kind === 'main'), [catalog]);
  const [picked, setPicked] = useState(() => acts[0]?.id ?? '');
  const markUpTo = () => {
    if (!picked) return;
    const plan = planRequiresClosure(catalog, useApp.getState().state.questMarks, game.id, picked, {
      includeSelf: true,
    });
    dispatchBulk(plan.action, `Marked ${plural(plan.missing.length, 'act', 'acts')} done`);
  };
  // On phones, Catch up… in the Story lane header already offers act catch-up without an extra banner.
  if (phone) return null;
  return (
    <section className="backlog-start" aria-labelledby={`${id}-title`} data-story-start={game.id}>
      <p id={`${id}-title`} className="backlog-start-title">
        Where are you in {game.name}?
      </p>
      {acts.length > 0 && (
        <div className="backlog-add backlog-start-pick">
          <label id={`${id}-act-label`} htmlFor={`${id}-act`} className="backlog-catchup-label">
            Last finished act
          </label>
          <Select
            id={`${id}-act`}
            aria-labelledby={`${id}-act-label`}
            className="backlog-select"
            value={picked}
            onChange={(event) => setPicked(event.target.value)}
          >
            {acts.map((quest) => (
              <option key={quest.id} value={quest.id}>
                {quest.series && quest.series !== quest.title ? `${quest.series} · ${quest.title}` : quest.title}
              </option>
            ))}
          </Select>
          <Btn size="sm" kind="primary" disabled={!picked} onClick={markUpTo}>
            Mark up to here
          </Btn>
        </div>
      )}
      <div className="backlog-peek-actions">
        <Btn size="sm" onClick={() => useUI.getState().openSettings('data')}>
          Import achievements
        </Btn>
        <Btn size="sm" onClick={() => useUI.getState().dismissStoryCatchUp(game.id)}>
          Skip
        </Btn>
      </div>
    </section>
  );
}

/** A row done through the quest it rewards: where that came from, and the ways to say otherwise. */
function DerivedVia({
  gameId,
  node,
  via,
  onJump,
}: {
  gameId?: string;
  node: TreeNode;
  via: TreeNode;
  onJump?: (ref: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const mark = (state: 'partial' | 'skipped') => {
    setOpen(false);
    if (!gameId) return;
    const undo = useApp.getState().dispatchAction({ kind: 'track.mark', gameId, ref: node.ref, state });
    if (undo)
      useUI
        .getState()
        .showUndo(`${node.title} ${state === 'partial' ? 'marked partial' : 'skipped'}`, () =>
          useApp.getState().dispatchAction(undo),
        );
  };
  return (
    <Popover
      label={`Done via ${via.title}`}
      open={open}
      onOpenChange={setOpen}
      trigger={(props) => (
        <Btn size="sm" className="backlog-via" {...props}>
          <span className="ws-tree-derived" aria-hidden>
            <CheckIcon />
          </span>
          Done via {via.title}
        </Btn>
      )}
    >
      <div className="backlog-add backlog-add-column">
        <Btn
          size="sm"
          onClick={() => {
            setOpen(false);
            onJump?.(via.ref);
          }}
        >
          Open {via.title}
        </Btn>
        <Btn size="sm" onClick={() => mark('partial')}>
          Mark partial
        </Btn>
        <Btn size="sm" onClick={() => mark('skipped')}>
          Skip
        </Btn>
      </div>
    </Popover>
  );
}

/** A title, then Add: the one small form every + opens. */
function QuickAdd({
  label,
  buttonLabel,
  placeholder,
  onAdd,
}: {
  label: string;
  buttonLabel: string;
  placeholder: string;
  onAdd: (title: string) => void;
}) {
  const [open, setOpen] = useState(false);
  const [title, setTitle] = useState('');
  return (
    <Popover
      label={label}
      open={open}
      onOpenChange={setOpen}
      align="end"
      trigger={(props) => (
        <Btn size="sm" {...props}>
          {buttonLabel}
        </Btn>
      )}
    >
      <form
        className="backlog-add"
        onSubmit={(event) => {
          event.preventDefault();
          const text = title.trim();
          if (!text) return;
          onAdd(text);
          setTitle('');
          setOpen(false);
        }}
      >
        <TextInput
          // A form that just opened is for typing into.
          autoFocus
          className="backlog-add-input"
          aria-label={placeholder}
          placeholder={placeholder}
          value={title}
          maxLength={200}
          onChange={(event) => setTitle(event.target.value)}
        />
        <Btn size="sm" kind="primary" type="submit" disabled={!title.trim()}>
          Add
        </Btn>
      </form>
    </Popover>
  );
}

/** Where a loose end can go: any node of its game that is not the item itself or one of its own children. */
function MoveUnder({ tree, node }: { tree: GameTree; node: TreeNode }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const needle = query.trim().toLowerCase();
  const inside = new Set<string>();
  const mark = (item: TreeNode) => {
    inside.add(item.ref);
    item.children.forEach(mark);
  };
  mark(node);
  const options = needle
    ? [...tree.nodesByRef.values()]
        .filter(
          (item) =>
            item.kind !== 'lane' &&
            item.kind !== 'part' &&
            !inside.has(item.ref) &&
            item.title.toLowerCase().includes(needle),
        )
        .slice(0, 8)
    : [];
  return (
    <Popover
      label={`Move ${node.title} under`}
      open={open}
      onOpenChange={setOpen}
      trigger={(props) => (
        <Btn size="sm" {...props}>
          Move under…
        </Btn>
      )}
    >
      <div className="backlog-add backlog-add-column">
        <SearchInput
          autoFocus
          containerClassName="backlog-add-input"
          aria-label="Find a parent"
          placeholder="Find a parent"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        {options.length > 0 && (
          <ul className="backlog-add-options" aria-label="Parents">
            {options.map((item) => (
              <li key={item.ref}>
                <Btn
                  kind="quiet"
                  size="sm"
                  className="backlog-add-option"
                  onClick={() => {
                    moveCustom([node.ref], item, `Moved under ${item.title}`);
                    setOpen(false);
                  }}
                >
                  {item.title}
                </Btn>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Popover>
  );
}

/** The selected row: what it is, where it stands, its deadline and reward, its notes, and its editor. */
function BacklogPeek({
  game,
  presetKey = null,
  linkIndex,
  tree,
  node,
  note,
  quest,
  events,
  now,
  onTick,
  onZoom,
  onJump,
}: {
  game?: Game;
  presetKey?: string | null;
  linkIndex?: LinkIndex | null;
  tree?: GameTree;
  node?: TreeNode;
  note?: Note;
  /** The player's own quest behind a custom row. */
  quest?: CustomQuest;
  events: readonly GameEvent[];
  now: number;
  onTick: () => void;
  onZoom?: () => void;
  onJump?: (ref: string) => void;
}) {
  if (note && !node)
    return (
      <div className="backlog-peek-body" data-peek="note">
        <h3>{note.title || 'Note'}</h3>
        <p className="backlog-note-body">{note.body}</p>
      </div>
    );
  if (!node) return null;
  const event = node.eventId ? events.find((item) => item.id === node.eventId) : undefined;
  const via = node.derivedFrom ? tree?.nodesByRef.get(node.derivedFrom) : undefined;
  const loose = Boolean(tree?.looseEnds.includes(node));
  const own = quest != null;
  // Tier A honesty on a catalog quest or part of a tree game: reviewed missables, or say they are not.
  const catalogNode =
    (node.kind === 'quest' || node.kind === 'part') && node.questId != null && !node.questId.startsWith('my:');
  const tierA =
    catalogNode && isAchievementGame(presetKey)
      ? (() => {
          const from = linkIndex?.tierAFrom ?? TIER_A_FROM[presetKey];
          const questNode = node.kind === 'part' && node.parentRef ? tree?.nodesByRef.get(node.parentRef) : node;
          return {
            from,
            covered: isTierACovered(questNode?.version ?? null, from),
            missables: linkIndex?.q[node.questId!]?.[1] ?? 0,
          };
        })()
      : null;
  const openEditor = () => {
    if (!game) return;
    if (event) useUI.getState().openSheet({ kind: 'event', gameId: game.id, eventId: event.id });
    else {
      useUI.getState().setGameTab('quests');
      openGame(game.id);
    }
  };
  return (
    <div key={node.ref} className="backlog-peek-body" data-peek={node.ref}>
      <p className="backlog-peek-kind">
        {KIND_LABELS[node.kind]}
        {game && ` · ${game.name}`}
      </p>
      <h3>{node.title}</h3>
      <p>
        <Pill variant={node.status === 'done' ? 'muted' : 'neutral'}>{STATUS_LABELS[node.status]}</Pill>
        {node.counts.total > 1 && (
          <span className="numeral">
            {' '}
            {node.counts.done}/{node.counts.total} done
          </span>
        )}
      </p>
      {via && node.derived === 'quest' ? (
        <div className="backlog-peek-via">
          <DerivedVia gameId={game?.id} node={node} via={via} onJump={onJump} />
        </div>
      ) : via ? (
        <p>Done via {via.title}</p>
      ) : null}
      {tierA && !tierA.covered && (
        <p className="backlog-peek-tier" data-tier-a="unreviewed">
          Missables not reviewed (reviewed from v{tierA.from} onward)
        </p>
      )}
      {tierA?.covered && tierA.missables > 0 && (
        <p className="backlog-peek-missable" data-tier-a="missable">
          <span aria-hidden>★ </span>
          {plural(tierA.missables, 'missable achievement', 'missable achievements')} here, earned by something extra
          along the way
        </p>
      )}
      {loose && quest?.parentTitle && <p data-formerly>Formerly under {quest.parentTitle}</p>}
      {node.lockedBy?.length ? (
        <p className="backlog-peek-links">
          {node.lockedBy.map((item) => (
            <Btn key={item.ref} size="sm" onClick={() => onJump?.(item.ref)}>
              Needs {item.title}
            </Btn>
          ))}
        </p>
      ) : null}
      {node.related?.length ? (
        <p className="backlog-peek-links">
          {node.related.map((item) => (
            <Btn key={item.ref} size="sm" onClick={() => onJump?.(item.ref)}>
              {item.kind === 'event' ? 'Event' : 'Quest'}: {item.title}
            </Btn>
          ))}
        </p>
      ) : null}
      {node.version && <p>Version {node.version}</p>}
      {event && event.end > now && <p>Ends in {fmtDur(event.end - now)}</p>}
      {event?.reward != null && <p>Pays {event.reward.toLocaleString()} premium currency</p>}
      {node.notes.length > 0 && (
        <ul className="backlog-peek-notes" aria-label="Notes">
          {node.notes.map((item) => (
            <li key={item.id}>{item.title || item.body.split('\n')[0]}</li>
          ))}
        </ul>
      )}
      <div className="backlog-peek-actions">
        {node.checkable && (
          <Btn size="sm" kind="primary" onClick={onTick}>
            {node.status === 'done' || node.status === 'skipped' ? 'Reopen' : 'Mark done'}
          </Btn>
        )}
        {onZoom && (
          <Btn size="sm" onClick={onZoom}>
            Zoom in
          </Btn>
        )}
        {game && (
          <Btn size="sm" onClick={openEditor}>
            Open editor
          </Btn>
        )}
      </div>
      {game && node.kind !== 'lane' && (
        <div className="backlog-peek-actions" role="group" aria-label="Add">
          <QuickAdd
            label={`Add a sub-item to ${node.title}`}
            buttonLabel="+ Sub-item"
            placeholder="Sub-item title"
            onAdd={(title) => addCustomNode(game.id, title, node)}
          />
          <QuickAdd
            label={`Add a group to ${node.title}`}
            buttonLabel="+ Group"
            placeholder="Group title"
            onAdd={(title) => addCustomNode(game.id, title, node, 'group')}
          />
          <Btn size="sm" onClick={() => useUI.getState().openSheet({ kind: 'event', gameId: game.id })}>
            + Event
          </Btn>
          <QuickAdd
            label={`Add a note to ${node.title}`}
            buttonLabel="+ Note"
            placeholder="Note title"
            onAdd={(title) => addAttachedNote(game.id, title, node)}
          />
        </div>
      )}
      {own && tree && (loose || quest) && (
        <div className="backlog-peek-actions" role="group" aria-label="Move">
          {quest?.parentRef && (
            <Btn size="sm" onClick={() => moveToStory([node.ref])}>
              Move to Story
            </Btn>
          )}
          <MoveUnder tree={tree} node={node} />
          <Btn
            size="sm"
            kind="danger"
            onClick={() => withUndo(`Deleted ${node.title}`, () => useApp.getState().deleteCustomQuest(quest!.id))}
          >
            Delete
          </Btn>
        </div>
      )}
    </div>
  );
}
