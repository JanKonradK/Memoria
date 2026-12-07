import { lazy, Suspense, useCallback, useDeferredValue, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  buildGameTree,
  catalogRegions,
  catalogSeries,
  catalogVersions,
  eventRef,
  flattenVisibleTree,
  isAchievementGame,
  isTierACovered,
  planCatchUpBeforeVersion,
  planCatchUpByGroup,
  planNodeTick,
  planRequiresClosure,
  presetForGame,
  shortDuration,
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
  type TreeLaneId,
  type TreeNode,
} from '@memoria/shared';
import { useApp } from '../store';
import { withUndo } from '../codes';
import { useLanSync } from '../lan-sync';
import { useUI, type BacklogPreset } from '../ui-store';
import { useMediaQuery, useNow } from '../hooks';
import { useEvents } from '../event-status';
import { getLinkIndex } from '../data/link-indexes';
import { useQuestCatalogs } from '../data/quest-catalogs';
import { SEED_EVENTS, SEED_RENAMED } from '../data/seed-feed';
import { openGame } from '../workspace-navigation';
import { fmtDur } from '../util';
import { rosterGames } from './roster';
import { Btn, Page, Segmented } from './ui';
import { Pill, Popover, Row, Section, Tick, Toolbar } from './primitives';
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

type LaneFilter = TreeLaneId | 'all';
type TreeAchMode = 'missable' | 'all' | 'only' | 'off';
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

/** Who this device is, and what to call another one. */
interface RowContext {
  localDevice: string;
  deviceName: (id: string) => string;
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
    ...(node?.kind === 'event' && node.end != null && node.end > now && row.status !== 'done'
      ? { deadline: deadline(node.end - now) }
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
  const remoteFeedRevision = useApp((store) => store.state.settings.remoteFeedVersion?.revision);
  const events = useEvents();
  const roster = useMemo(() => rosterGames(allGames), [allGames]);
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
  const setPreset = (next: BacklogPreset) => {
    if (chosenPreset === undefined) setOwnPreset(next);
    onPresetChange?.(next);
  };
  const [lane, setLane] = useState<LaneFilter>('all');
  // Miliastra is opt-in, and the choice is remembered on this device (Settings → Games turns it on too).
  const miliastra = useUI((ui) => ui.showMiliastra);
  const setMiliastra = useUI((ui) => ui.setShowMiliastra);
  const [query, setQuery] = useState('');
  const search = useDeferredValue(query.trim());
  const [hideDone, setHideDone] = useState(false);
  const [newOnly, setNewOnly] = useState(false);
  const [achMode, setAchMode] = useState<TreeAchMode>('missable');
  const localDevice = useApp((store) => store.history.deviceId);
  const peers = useLanSync((store) => store.peers);
  const rowContext = useMemo<RowContext>(
    () => ({
      localDevice,
      deviceName: (id) => peers.find((peer) => peer.id === id)?.name ?? 'another device',
    }),
    [localDevice, peers],
  );
  const [expanded, setExpanded] = useState<Record<string, ReadonlySet<string>>>({});
  const [zoom, setZoom] = useState<Record<string, string | null>>({});
  const [selected, setSelected] = useState<Selection | null>(null);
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
  const activeFilterCount = Number(hideDone) + Number(newOnly) + Number(achMode !== 'missable');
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
  const hasGenshin = games.some((game) => presetKeyOf(game) === 'genshin');
  const laneOptions: { value: LaneFilter; label: string }[] = [
    { value: 'all', label: 'All' },
    { value: 'story', label: 'Story' },
    { value: 'events', label: 'This patch' },
    { value: 'endgame', label: 'Endgame' },
    ...(hasGenshin ? [{ value: 'miliastra' as const, label: 'Miliastra' }] : []),
  ];
  const chooseLane = (next: LaneFilter) => {
    setLane(next);
    // Miliastra is opt-in: asking for its lane turns it on.
    if (next === 'miliastra') setMiliastra(true);
  };

  /** Opens a node's branch, selects it and scrolls to it; false when no tree in scope holds it. */
  const reveal = useCallback(
    (ref: string): boolean => {
      for (const [gameId, tree] of trees) {
        const node = tree.nodesByRef.get(ref);
        if (!node) continue;
        const branch = new Set<string>();
        for (let at = node.parentRef; at; at = tree.nodesByRef.get(at)?.parentRef ?? null) branch.add(at);
        setExpanded((current) => ({ ...current, [gameId]: new Set([...(current[gameId] ?? []), ...branch]) }));
        setZoom((current) => ({ ...current, [gameId]: null }));
        setLane('all');
        setQuery('');
        setNewOnly(false);
        setAchMode((current) => (current === 'only' ? 'missable' : current));
        setSelected({ gameId, ref });
        requestAnimationFrame(() =>
          document.querySelector(`[data-ref="${CSS.escape(ref)}"]`)?.scrollIntoView?.({ block: 'center' }),
        );
        return true;
      }
      return false;
    },
    [trees],
  );
  const jumpTo = (ref: string) => {
    if (preset !== 'all') setPreset('all');
    if (!reveal(ref)) setNotice('That item is not in this view.');
  };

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

  const toggle = (gameId: string, ref: string) =>
    setExpanded((current) => {
      const set = new Set(current[gameId] ?? []);
      if (set.has(ref)) set.delete(ref);
      else set.add(ref);
      return { ...current, [gameId]: set };
    });
  const select = (gameId: string, ref: string) => setSelected({ gameId, ref });
  const selectedTree = selected ? trees.get(selected.gameId) : undefined;
  const selectedNode = selected ? selectedTree?.nodesByRef.get(selected.ref) : undefined;
  const selectedNote = selected?.ref.startsWith('note:')
    ? notes.find((note) => note.id === selected.ref.slice(5) && !note.deleted)
    : undefined;
  const selectedQuest =
    selectedNode && (selectedNode.kind === 'custom' || selectedNode.kind === 'group')
      ? customQuests.find((quest) => `my:${quest.id}` === selectedNode.ref && !quest.deleted)
      : undefined;
  const selectedGame = selected ? roster.find((game) => game.id === selected.gameId) : undefined;
  const selectedPreset = selectedGame ? presetKeyOf(selectedGame) : null;
  const peek =
    selected && (selectedNode || selectedNote) ? (
      <BacklogPeek
        game={selectedGame}
        presetKey={selectedPreset}
        linkIndex={getLinkIndex(
          selectedPreset,
          remoteFeedRevision,
          SEED_EVENTS,
          selectedPreset ? catalogs[selectedPreset]?.quests : undefined,
        )}
        tree={selectedTree}
        node={selectedNode}
        note={selectedNote}
        quest={selectedQuest}
        events={events}
        now={now}
        onJump={jumpTo}
        onTick={() => void tick(selected.gameId, selected.ref)}
        onZoom={
          selectedNode && selectedNode.children.length > 0
            ? () => {
                setPreset('all');
                setZoom((current) => ({ ...current, [selected.gameId]: selectedNode.ref }));
                if (!wide) setSelected(null);
              }
            : undefined
        }
      />
    ) : null;

  const body =
    preset === 'all' ? (
      games.map((game) => {
        const tree = trees.get(game.id)!;
        const presetKey = presetKeyOf(game);
        const linkIndex = getLinkIndex(
          presetKey,
          remoteFeedRevision,
          SEED_EVENTS,
          presetKey ? catalogs[presetKey]?.quests : undefined,
        );
        return (
          <GameTreeView
            key={game.id}
            game={game}
            tree={tree}
            presetKey={presetKey}
            catalog={presetKey ? catalogs[presetKey]?.quests : undefined}
            linkIndex={linkIndex}
            achMode={achMode}
            showName={!scopedGame}
            lane={lane}
            search={search}
            hideDone={hideDone}
            newOnly={newOnly}
            rowContext={rowContext}
            customQuests={customQuests}
            onJumpRef={jumpTo}
            expanded={expanded[game.id] ?? EMPTY}
            zoomRef={zoom[game.id] ?? null}
            now={now}
            onTick={(ref) => void tick(game.id, ref)}
            onToggle={(ref) => toggle(game.id, ref)}
            onZoom={(ref) => setZoom((current) => ({ ...current, [game.id]: ref }))}
            onOpen={(ref) => select(game.id, ref)}
            selectedRef={selected?.gameId === game.id ? selected.ref : null}
          />
        );
      })
    ) : preset === 'achievements' ? (
      <Suspense fallback={null}>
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
        onOpen={(gameId, ref) => select(gameId, ref)}
        refOf={(event) => {
          const tree = trees.get(event.gameId);
          for (const node of tree?.nodesByRef.values() ?? []) if (node.eventId === event.id) return node.ref;
          return `ev:id:${event.id}`;
        }}
      />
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
            <input
              type="search"
              className="backlog-search backlog-phone-search"
              placeholder="Search backlog"
              aria-label="Search the backlog"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            <select
              aria-label="Lanes"
              className="backlog-toggle backlog-select backlog-phone-lane"
              value={lane}
              onChange={(event) => chooseLane(event.target.value as LaneFilter)}
            >
              {laneOptions.map((opt) => (
                <option key={opt.value} value={opt.value}>
                  {opt.label}
                </option>
              ))}
            </select>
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
                <div className="backlog-filter-toggles">
                  <button
                    type="button"
                    className="backlog-toggle"
                    aria-pressed={hideDone}
                    onClick={() => setHideDone((value) => !value)}
                  >
                    Hide done
                  </button>
                  <button
                    type="button"
                    className="backlog-toggle"
                    aria-pressed={newOnly}
                    onClick={() => setNewOnly((value) => !value)}
                  >
                    New this patch
                  </button>
                </div>
                <label className="backlog-catchup-step">
                  <span className="backlog-catchup-label">Achievements</span>
                  <select
                    aria-label="Tree achievements"
                    className="backlog-toggle backlog-select"
                    value={achMode}
                    onChange={(event) => setAchMode(event.target.value as TreeAchMode)}
                  >
                    <option value="missable">🏆 Missable</option>
                    <option value="all">🏆 All</option>
                    <option value="only">🏆 Only</option>
                    <option value="off">🏆 Off</option>
                  </select>
                </label>
              </div>
            </Sheet>
          </div>
        ) : (
          <Toolbar
            label="Backlog filters"
            sticky
            filters={<Segmented ariaLabel="Lanes" options={laneOptions} value={lane} onChange={chooseLane} />}
            trailing={
              <>
                <input
                  type="search"
                  className="backlog-search"
                  placeholder="Search the backlog"
                  aria-label="Search the backlog"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
                <button
                  type="button"
                  className="backlog-toggle"
                  aria-pressed={hideDone}
                  onClick={() => setHideDone((value) => !value)}
                >
                  Hide done
                </button>
                <button
                  type="button"
                  className="backlog-toggle"
                  aria-pressed={newOnly}
                  onClick={() => setNewOnly((value) => !value)}
                >
                  New this patch
                </button>
                <select
                  aria-label="Tree achievements"
                  className="backlog-toggle backlog-select"
                  value={achMode}
                  onChange={(event) => setAchMode(event.target.value as TreeAchMode)}
                >
                  <option value="missable">🏆 Missable</option>
                  <option value="all">🏆 All</option>
                  <option value="only">🏆 Only</option>
                  <option value="off">🏆 Off</option>
                </select>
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
          {body}
        </div>
        {wide && preset !== 'achievements' && (
          <aside className="backlog-peek" aria-label="Details">
            {peek ?? <p className="backlog-empty">Choose a row to see its details.</p>}
          </aside>
        )}
      </div>
      {!wide && preset !== 'achievements' && (
        <Sheet open={Boolean(peek)} onClose={() => setSelected(null)} title={selectedNode?.title ?? 'Note'}>
          {peek}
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
  presetKey = null,
  catalog,
  linkIndex,
  achMode = 'missable',
  showName,
  lane,
  search,
  hideDone,
  newOnly = false,
  rowContext,
  customQuests = [],
  onJumpRef,
  expanded,
  zoomRef,
  now,
  onTick,
  onToggle,
  onZoom,
  onOpen,
  selectedRef,
}: {
  game: Game;
  tree: GameTree;
  presetKey?: string | null;
  /** The game's quest catalog, once loaded: catch-up and the first-run card need it. */
  catalog?: readonly CatalogQuest[];
  linkIndex?: LinkIndex | null;
  achMode?: TreeAchMode;
  showName: boolean;
  lane: LaneFilter;
  search: string;
  hideDone: boolean;
  newOnly?: boolean;
  rowContext?: RowContext;
  customQuests?: readonly CustomQuest[];
  onJumpRef?: (ref: string) => void;
  expanded: ReadonlySet<string>;
  zoomRef: string | null;
  now: number;
  onTick: (ref: string) => void;
  onToggle: (ref: string) => void;
  onZoom: (ref: string | null) => void;
  onOpen: (ref: string) => void;
  selectedRef?: string | null;
}) {
  const zoomed = zoomRef ? tree.nodesByRef.get(zoomRef) : undefined;
  const questMarks = useApp((store) => store.state.questMarks);
  const dismissed = useUI((ui) => ui.storyCatchUpDismissed[game.id] === true);
  const hasCatalog = Boolean(catalog?.length);
  // First run on a tree game: nothing of its story marked yet, and the card not skipped.
  const firstRun = useMemo(
    () => isAchievementGame(presetKey) && hasCatalog && !dismissed && !storyHasAnyMark(catalog!, questMarks, game.id),
    [presetKey, hasCatalog, catalog, dismissed, questMarks, game.id],
  );
  const activeNow = tree.activeNow.map((item) => ({
    id: item.ref,
    label: item.title,
    detail: item.end > now ? `ends in ${fmtDur(item.end - now)}` : undefined,
  }));
  const markState = (ref: string, title: string, state: 'partial' | 'skipped') => {
    const undo = useApp.getState().dispatchAction({ kind: 'track.mark', gameId: game.id, ref, state });
    if (undo)
      useUI
        .getState()
        .showUndo(`${title} ${state === 'partial' ? 'marked partial' : 'skipped'}`, () =>
          useApp.getState().dispatchAction(undo),
        );
  };
  const getRowMenu = (row: TreeListRow): ContextMenuEntry[] | null => {
    const node = tree.nodesByRef.get(row.ref);
    if (!node) return null;
    const items: ContextMenuEntry[] = [];
    if (node.checkable) {
      items.push({
        id: 'tick',
        label: row.status === 'done' || row.status === 'skipped' ? 'Reopen' : 'Mark done',
        onSelect: () => onTick(row.ref),
      });
    }
    if (node.kind !== 'lane' && node.kind !== 'event' && (node.checkable || row.derived === 'quest')) {
      if (row.status !== 'partial') {
        items.push({ id: 'partial', label: 'Mark partial', onSelect: () => markState(row.ref, node.title, 'partial') });
      }
      if (row.status !== 'skipped') {
        items.push({ id: 'skip', label: 'Skip', onSelect: () => markState(row.ref, node.title, 'skipped') });
      }
    }
    if (row.hasChildren) {
      items.push(
        { id: 'expand', label: row.expanded ? 'Collapse' : 'Expand', onSelect: () => onToggle(row.ref) },
        { id: 'zoom', label: 'Zoom in', onSelect: () => onZoom(row.ref) },
      );
    }
    if (node.kind !== 'lane') {
      items.push({ id: 'details', label: 'Open details', onSelect: () => onOpen(row.ref) });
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
  };
  const handlers = {
    onTick: (row: TreeListRow) => onTick(row.ref),
    onToggleExpand: (row: TreeListRow) => onToggle(row.ref),
    onZoom,
    onOpen: (row: TreeListRow) => onOpen(row.ref),
    onJumpRef,
    selectedRef,
    getRowMenu,
  };
  const formerly = (ref: string) =>
    customQuests.find((quest) => `my:${quest.id}` === ref && !quest.deleted)?.parentTitle;
  const onlyWithAch = useMemo(
    () =>
      achMode === 'only' && linkIndex ? (node: TreeNode) => Boolean(achCountsFor(node, linkIndex)?.[0]) : undefined,
    [achMode, linkIndex],
  );
  const lanes = tree.lanes.filter((item) => lane === 'all' || item.lane === lane);
  const sections = zoomed
    ? [
        (() => {
          const view = flattenVisibleTree(tree, {
            expanded,
            zoomRef,
            hideDone,
            search,
            newOnly,
            now,
            only: onlyWithAch,
          });
          const crumbs: TreeCrumb[] = [
            { ref: null, label: game.short || game.name },
            ...view.breadcrumbs.map((crumb) => ({ ref: crumb.ref, label: crumb.title })),
          ];
          return (
            <TreeList
              key="zoom"
              label={`${zoomed.title} in ${game.name}`}
              rows={view.rows.map((row) => listRow(tree, row, now, rowContext, linkIndex, achMode))}
              breadcrumbs={crumbs}
              color={game.color}
              {...handlers}
            />
          );
        })(),
      ]
    : lanes.map((item) => {
        const view = flattenVisibleTree(tree, {
          expanded,
          lane: item.lane,
          hideDone,
          search,
          newOnly,
          now,
          only: onlyWithAch,
        });
        const chips = item.lane === 'events' ? activeNow : [];
        const action =
          item.lane === 'story' ? (
            <div className="backlog-lane-actions">
              {hasCatalog && <CatchUp game={game} catalog={catalog!} />}
              <QuickAdd
                label={`Add to Story in ${game.name}`}
                buttonLabel="+ Add"
                placeholder="Quest or task title"
                onAdd={(title) => addCustomNode(game.id, title)}
              />
            </div>
          ) : item.lane === 'events' ? (
            <Btn size="sm" onClick={() => useUI.getState().openSheet({ kind: 'event', gameId: game.id })}>
              + Event
            </Btn>
          ) : undefined;
        if (!view.rows.length && !chips.length && !action) return null;
        return (
          <Section
            key={item.ref}
            level={showName ? 3 : 2}
            title={item.title}
            count={item.counts.total - item.counts.done}
            className="backlog-lane"
            action={action}
          >
            {item.lane === 'story' && firstRun && <StoryStartCard game={game} catalog={catalog!} />}
            <TreeList
              label={`${item.title} in ${game.name}`}
              rows={view.rows.map((row) => listRow(tree, row, now, rowContext, linkIndex, achMode))}
              activeNow={chips}
              color={game.color}
              {...handlers}
            />
          </Section>
        );
      });
  const loose = !zoomed && tree.looseEnds.length > 0 && lane === 'all' && (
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
      <TreeList
        label={`Loose ends in ${game.name}`}
        rows={looseRows(tree, expanded, now, formerly, rowContext)}
        color={game.color}
        {...handlers}
      />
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
  showGame,
  now,
  onOpen,
  onToggleDone,
  onEdit,
}: {
  event: GameEvent;
  game: Game;
  showGame: boolean;
  now: number;
  onOpen: () => void;
  onToggleDone: () => void;
  onEdit: () => void;
}) {
  const left = event.end - now;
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
    <div role="listitem">
      <Row
        data-event-id={event.id}
        title={event.name}
        meta={showGame ? game.name : undefined}
        onActivate={onOpen}
        {...menu}
        leading={
          <button type="button" className="backlog-tick" aria-label={`Mark ${event.name} done`} onClick={onToggleDone}>
            <Tick color={game.color} checked={false} fraction={event.partsDone ? 0.5 : undefined} checkEnter="auto" />
          </button>
        }
        trailing={<Pill variant={deadline(left)?.tone ?? 'neutral'}>{fmtDur(left)}</Pill>}
      />
    </div>
  );
}

/** Open timed events: the next 14 days by deadline ('ending-soon') or grouped by day ('deadline'). */
function DeadlineList({
  mode,
  games,
  events,
  now,
  onOpen,
  refOf,
}: {
  mode: 'ending-soon' | 'deadline';
  games: readonly Game[];
  events: readonly GameEvent[];
  now: number;
  onOpen: (gameId: string, ref: string) => void;
  refOf: (event: GameEvent) => string;
}) {
  const toggleEventDone = useApp((store) => store.toggleEventDone);
  const byId = new Map(games.map((game) => [game.id, game]));
  const open = events
    .filter(
      (event) =>
        !event.deleted &&
        byId.has(event.gameId) &&
        !NOT_TODO.has(event.type) &&
        event.done !== true &&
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
  const row = (event: GameEvent) => (
    <DeadlineRow
      key={event.id}
      event={event}
      game={byId.get(event.gameId)!}
      showGame={games.length > 1}
      now={now}
      onOpen={() => onOpen(event.gameId, refOf(event))}
      onToggleDone={() => toggleEventDone(event.id)}
      onEdit={() => useUI.getState().openSheet({ kind: 'event', gameId: event.gameId, eventId: event.id })}
    />
  );
  if (mode === 'ending-soon')
    return (
      <div role="list" aria-label="Ending soon">
        {open.map(row)}
      </div>
    );
  const days = new Map<string, GameEvent[]>();
  const format = new Intl.DateTimeFormat(undefined, { weekday: 'short', day: 'numeric', month: 'short' });
  for (const event of open) {
    const label = format.format(event.end);
    days.set(label, [...(days.get(label) ?? []), event]);
  }
  return (
    <>
      {[...days].map(([label, list]) => (
        <Section key={label} level={2} title={label} count={list.length} className="backlog-day">
          <div role="list" aria-label={label}>
            {list.map(row)}
          </div>
        </Section>
      ))}
    </>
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
 * "Catch up…" on the Story lane: everything before a version, or a whole
 * series or region, each one quest-level mark per quest in one bulk write.
 */
function CatchUp({ game, catalog }: { game: Game; catalog: readonly CatalogQuest[] }) {
  const id = useId();
  const [open, setOpen] = useState(false);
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
      onOpenChange={setOpen}
      align="end"
      trigger={(props) => (
        <Btn size="sm" {...props}>
          Catch up…
        </Btn>
      )}
    >
      <div className="backlog-catchup">
        {versions.length > 0 && (
          <div className="backlog-catchup-step" role="group" aria-labelledby={`${id}-version`}>
            <label id={`${id}-version`} htmlFor={`${id}-version-select`} className="backlog-catchup-label">
              Everything before version
            </label>
            <div className="backlog-add">
              <select
                id={`${id}-version-select`}
                className="backlog-toggle backlog-select"
                value={version}
                onChange={(event) => setVersion(event.target.value)}
              >
                {versions.map((value) => (
                  <option key={value} value={value}>
                    {value}
                  </option>
                ))}
              </select>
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
              <select
                id={`${id}-group-select`}
                className="backlog-toggle backlog-select"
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
              </select>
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
  const [sheetOpen, setSheetOpen] = useState(false);
  const acts = useMemo(() => catalog.filter((quest) => quest.kind === 'main'), [catalog]);
  const [picked, setPicked] = useState(() => (phone ? '' : (acts[0]?.id ?? '')));
  const questMarks = useApp((store) => store.state.questMarks);
  const previewCount = useMemo(() => {
    if (!picked) return 0;
    return planRequiresClosure(catalog, questMarks, game.id, picked, { includeSelf: true }).missing.length;
  }, [catalog, questMarks, game.id, picked]);
  const markUpTo = () => {
    if (!picked) return;
    const plan = planRequiresClosure(catalog, useApp.getState().state.questMarks, game.id, picked, {
      includeSelf: true,
    });
    dispatchBulk(plan.action, `Marked ${plural(plan.missing.length, 'act', 'acts')} done`);
    setSheetOpen(false);
  };
  if (phone) {
    return (
      <section
        className="backlog-start backlog-start-compact"
        aria-labelledby={`${id}-title`}
        data-story-start={game.id}
      >
        <p id={`${id}-title`} className="backlog-start-title">
          Set story progress
        </p>
        <div className="backlog-start-compact-end">
          <Btn size="sm" onClick={() => setSheetOpen(true)}>
            Choose act
          </Btn>
          <button
            type="button"
            className="backlog-start-dismiss"
            aria-label={`Skip story progress for ${game.name}`}
            onClick={() => useUI.getState().dismissStoryCatchUp(game.id)}
          >
            <svg
              viewBox="0 0 20 20"
              width="16"
              height="16"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.8"
              aria-hidden
            >
              <path d="M5 5l10 10M15 5 5 15" strokeLinecap="round" />
            </svg>
          </button>
        </div>
        <Sheet open={sheetOpen} onClose={() => setSheetOpen(false)} title={`Where are you in ${game.name}?`}>
          <div className="backlog-filter-sheet">
            {acts.length > 0 && (
              <div className="backlog-catchup-step">
                <label htmlFor={`${id}-act`} className="backlog-catchup-label">
                  Last finished act
                </label>
                <select
                  id={`${id}-act`}
                  className="backlog-toggle backlog-select"
                  value={picked}
                  onChange={(event) => setPicked(event.target.value)}
                >
                  <option value="">Choose last finished act…</option>
                  {acts.map((quest) => (
                    <option key={quest.id} value={quest.id}>
                      {quest.series && quest.series !== quest.title ? `${quest.series} · ${quest.title}` : quest.title}
                    </option>
                  ))}
                </select>
                {picked && (
                  <p className="backlog-catchup-count numeral" aria-live="polite">
                    Marks {plural(previewCount, 'act', 'acts')} done
                  </p>
                )}
                <Btn size="sm" kind="primary" disabled={!picked || !previewCount} onClick={markUpTo}>
                  Mark up to here
                </Btn>
              </div>
            )}
            <div className="backlog-peek-actions">
              <Btn
                size="sm"
                onClick={() => {
                  setSheetOpen(false);
                  useUI.getState().openSettings('data');
                }}
              >
                Import achievements
              </Btn>
              <Btn
                size="sm"
                onClick={() => {
                  setSheetOpen(false);
                  useUI.getState().dismissStoryCatchUp(game.id);
                }}
              >
                Skip
              </Btn>
            </div>
          </div>
        </Sheet>
      </section>
    );
  }
  return (
    <section className="backlog-start" aria-labelledby={`${id}-title`} data-story-start={game.id}>
      <p id={`${id}-title`} className="backlog-start-title">
        Where are you in {game.name}?
      </p>
      {acts.length > 0 && (
        <div className="backlog-add backlog-start-pick">
          <label htmlFor={`${id}-act`} className="backlog-catchup-label">
            Last finished act
          </label>
          <select
            id={`${id}-act`}
            className="backlog-toggle backlog-select"
            value={picked}
            onChange={(event) => setPicked(event.target.value)}
          >
            {acts.map((quest) => (
              <option key={quest.id} value={quest.id}>
                {quest.series && quest.series !== quest.title ? `${quest.series} · ${quest.title}` : quest.title}
              </option>
            ))}
          </select>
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
            ✓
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
        <input
          // A form that just opened is for typing into.
          autoFocus
          className="backlog-search backlog-add-input"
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
        <input
          autoFocus
          type="search"
          className="backlog-search backlog-add-input"
          aria-label="Find a parent"
          placeholder="Find a parent"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        {options.length > 0 && (
          <ul className="backlog-add-options" aria-label="Parents">
            {options.map((item) => (
              <li key={item.ref}>
                <button
                  type="button"
                  className="backlog-toggle"
                  onClick={() => {
                    moveCustom([node.ref], item, `Moved under ${item.title}`);
                    setOpen(false);
                  }}
                >
                  {item.title}
                </button>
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
