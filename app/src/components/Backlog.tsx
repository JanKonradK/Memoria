import { lazy, Suspense, useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import {
  buildGameTree,
  eventRef,
  morningOf,
  planNodeTick,
  planRequiresClosure,
  type CatalogQuest,
  type Game,
  type GameTree,
} from '@memoria/shared';
import { useApp } from '../store';
import { useLanSync } from '../lan-sync';
import { useUI, type BacklogPreset } from '../ui-store';
import { useMediaQuery, useNow } from '../hooks';
import { useEvents } from '../event-status';
import { getLinkIndex } from '../data/link-indexes';
import { useQuestCatalogs } from '../data/quest-catalogs';
import { SEED_EVENTS } from '../data/seed-feed';
import { gameInk } from '../game-color';
import { useGround } from '../theme';
import { rosterGames, useIdentityColors } from './roster';
import { Btn, Page, Segmented } from './ui';
import { PageBar, PageBarEnd, PageBarViews, PageTitle } from './shell/PageBar';
import { Sheet } from './Sheet';
import { confirmDialog } from './ConfirmDialog';
import { GameScopeChip } from './workspace/GameScopeChip';
import { GameStrip } from './workspace/GameStrip';
import { GameDrawer, useDrawerShortcut } from './workspace/GameDrawer';
import { Toast } from './workspace/Toast';
import { dispatchBulk } from './backlog/actions';
import { BacklogFilters, ClosureBanner, type ClosureOffer } from './backlog/BacklogFilters';
import { BacklogPeek } from './backlog/BacklogPeek';
import { DeadlineList } from './backlog/DeadlineList';
import { GameTreeView } from './backlog/GameTreeView';
import { LooseNotes } from './backlog/LooseNotes';
import {
  ancestorRefs,
  BACKLOG_PRESETS,
  buildGameView,
  EMPTY,
  ENDING_SOON_MS,
  FEED,
  findCustomQuest,
  isFinished,
  isTypingIn,
  plural,
  presetKeyOf,
  type GameView,
  type RowContext,
  type Selection,
} from './backlog/model';
import '../notes.css';
import './backlog.css';

const AchievementsView = lazy(() =>
  import('./workspace/AchievementsView').then((module) => ({ default: module.AchievementsView })),
);

export type { BacklogPreset };
export { BACKLOG_PRESETS, ENDING_SOON_MS };

interface BacklogPageProps {
  scopedGameId?: string | null;
  onScopeChange?: (gameId: string | null) => void;
  initialPreset?: BacklogPreset;
  preset?: BacklogPreset;
  onPresetChange?: (preset: BacklogPreset) => void;
  focusRef?: string | null;
  onFocusHandled?: () => void;
  onOpenDrawer?: (gameId: string) => void;
  now?: number;
}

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
}: BacklogPageProps) {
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

  const { expanded, zoom, lane, hideDone, newOnly, achMode } = useUI((ui) => ui.backlogView);
  const setView = useUI((ui) => ui.setBacklogView);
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
  const [treeFocus, setTreeFocus] = useState<Selection | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [closure, setClosure] = useState<ClosureOffer | null>(null);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const handledFocus = useRef<string | null>(null);
  const wide = useMediaQuery('(min-width: 900px)');
  const phone = useMediaQuery('(max-width: 767px)');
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
  const clearFilters = () => {
    setQuery('');
    setView({ lane: 'all', hideDone: false, newOnly: false, achMode: 'missable' });
    searchRef.current?.focus();
  };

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

  const reveal = useCallback(
    (ref: string): boolean => {
      for (const [gameId, tree] of trees) {
        const node = tree.nodesByRef.get(ref);
        if (!node) continue;
        const branch = ancestorRefs(tree, ref);
        setView((current) => ({
          expanded: { ...current.expanded, [gameId]: new Set([...(current.expanded[gameId] ?? []), ...branch]) },
          zoom: { ...current.zoom, [gameId]: null },
          lane: 'all',
          newOnly: false,
          achMode: current.achMode === 'only' ? 'missable' : current.achMode,
          ...(isFinished(node.status) ? { hideDone: false } : {}),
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
      const next = isFinished(node.status) ? null : 'done';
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
      if (undo && plan.fanOutCount > 0 && plan.toastText) {
        useUI.getState().showUndo(plan.toastText, () => useApp.getState().dispatchAction(undo));
      }
      const catalog = next === 'done' && node.kind === 'quest' ? catalogOf(gameId) : undefined;
      if (undo && catalog) {
        const earlier = planRequiresClosure(catalog, useApp.getState().state.questMarks, gameId, ref);
        setClosure(
          earlier.missing.length ? { gameId, questId: ref, title: node.title, missing: earlier.missing } : null,
        );
      }
    },
    [trees, catalogOf],
  );

  const markClosure = () => {
    if (!closure) return;
    const catalog = catalogOf(closure.gameId);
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
      const left = focus ? tree?.nodesByRef.get(focus) : undefined;
      if (left?.kind === 'lane') focus = left.children[0]?.ref;
      const branch = focus && tree ? ancestorRefs(tree, focus) : EMPTY;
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

  const peekFor = (sel: Selection | null) => {
    if (!sel) return null;
    const tree = trees.get(sel.gameId);
    const node = tree?.nodesByRef.get(sel.ref);
    const note = sel.ref.startsWith('note:')
      ? notes.find((item) => item.id === sel.ref.slice(5) && !item.deleted)
      : undefined;
    if (!node && !note) return null;
    const quest =
      node && (node.kind === 'custom' || node.kind === 'group') ? findCustomQuest(customQuests, node.ref) : undefined;
    return (
      <BacklogPeek
        game={roster.find((item) => item.id === sel.gameId)}
        linkIndex={linkIndexes.get(sel.gameId)}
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
  const [sheetSelection, setSheetSelection] = useState<Selection | null>(null);
  if (selected && selected !== sheetSelection) setSheetSelection(selected);
  const sheetShown = selected ?? sheetSelection;
  const sheetPeek = selected ? peek : peekFor(sheetSelection);
  const sheetNode = sheetShown ? trees.get(sheetShown.gameId)?.nodesByRef.get(sheetShown.ref) : undefined;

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
        games.map((game) => (
          <GameTreeView
            key={game.id}
            game={game}
            tree={trees.get(game.id)!}
            view={gameViews.get(game.id)!}
            catalog={catalogOf(game.id)}
            color={inkOf(game)}
            showName={!scopedGame}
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
        ))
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
      <LooseNotes
        games={games}
        roster={roster}
        identity={identity}
        trees={trees}
        notes={notes}
        scopedGame={scopedGame}
        now={now}
      />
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
      {preset === 'all' && (
        <BacklogFilters
          phone={phone}
          hasGenshin={hasGenshin}
          searchRef={searchRef}
          query={query}
          onQueryChange={setQuery}
        />
      )}
      <div className="backlog-panes" data-wide={(wide && preset !== 'achievements') || undefined}>
        <div className="backlog-main">
          {closure && preset === 'all' && (
            <ClosureBanner
              key={closure.questId}
              closure={closure}
              onMark={markClosure}
              onDismiss={() => setClosure(null)}
            />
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
