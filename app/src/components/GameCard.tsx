import { useCallback, useEffect, useId, useMemo, useState, type ReactNode } from 'react';
import type { AppState, EventProgress, GameEvent, GameUrgency, Snapshot } from '@memoria/shared';
import { useDerived } from '../selectors';
import { useApp } from '../store';
import { useUI } from '../ui-store';
import { useMediaQuery } from '../hooks';
import { readingSource } from '../reading-source';
import { passSession, sessionNeed, sessionResource, useSession } from '../session-focus';
import { resolveEvents } from '../event-status';
import { Ago } from './Ago';
import { GameEvents } from './GameEvents';
import { LaunchButton } from './GameLaunch';
import { Reveal } from './primitives';
import { useIdentityColors } from './roster';
import { Btn } from './ui';
import { ChecklistControls } from './game-card/ChecklistControls';
import { EventStrip } from './game-card/EventStrip';
import { GameControlsHeader } from './game-card/GameControlsHeader';
import { EnergyControlRow, QuickSpendControls, ResourceControls } from './game-card/ResourceControls';
import { EventTick, groupChecklist, hiddenRows, type GameControlActions } from './game-card/shared';

export { EventTick, EventStrip, hiddenRows, EnergyControlRow, QuickSpendControls, groupChecklist };
export type { GameControlActions };

/** A reading older than this shows when it was taken. */
const STALE_READING_MS = 12 * 60 * 60_000;
/** A session the PC never saw end stops leading the page after this long. */
const SESSION_MAX_MS = 8 * 60 * 60_000;

function useBackShortcut(onBack?: () => void) {
  useEffect(() => {
    if (!onBack) return;
    const returnToToday = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.isComposing || event.repeat) return;
      if (!(event.key === 'ArrowLeft' && event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey)) return;
      event.preventDefault();
      // Let the top overlay keep its own dismissal and unsaved-change guard.
      if (
        useUI.getState().sheet ||
        document.querySelector('[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]')
      ) {
        document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
        return;
      }
      if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
      onBack();
    };
    document.addEventListener('keydown', returnToToday);
    return () => document.removeEventListener('keydown', returnToToday);
  }, [onBack]);
}

function buildReadingNote(
  mainResource: AppState['resources'][number] | undefined,
  mainSnap: Snapshot | undefined,
  now: number,
  paused: boolean,
): { resourceId: string; label: ReactNode } | undefined {
  if (!mainResource || paused) return undefined;
  const source = readingSource(mainSnap, now);
  const observedAt = mainSnap ? (mainSnap.provenance?.observedAt ?? mainSnap.takenAt) : 0;
  const stale = !mainSnap || !source || source.kind === 'estimate' || now - observedAt > STALE_READING_MS;
  const readFor = source?.kind === 'account' || source?.kind === 'screenshot';
  if (!stale && !readFor) return undefined;

  const label = !source ? (
    'No reading yet'
  ) : source.kind === 'estimate' ? (
    source.label
  ) : (
    <Ago
      at={observedAt}
      now={now}
      verb={
        source.kind === 'account'
          ? `Read from ${source.provider ?? 'your account'}`
          : source.kind === 'screenshot'
            ? 'Read from a screenshot'
            : 'Updated'
      }
    />
  );
  return { resourceId: mainResource.id, label };
}

/** Pure control surface shared by the regular card and the desktop focus bay. */
export function GameControlsView({
  entry,
  state,
  actions,
  now,
  layout = 'card',
  columns = 1,
  onOpenEvent,
  onBack,
  actionsEnd,
  aside,
  heading = true,
  split = false,
}: {
  /** False where the page bar already names the game and holds its actions. */
  heading?: boolean;
  /** A game's own page: energy, tasks, and events with the aside each take a column. */
  split?: boolean;
  entry: GameUrgency;
  state: AppState;
  actions: GameControlActions;
  now: number;
  layout?: 'card' | 'focus';
  columns?: 1 | 2 | 3;
  onOpenEvent: (eventId: string, gameId: string) => void;
  onBack?: () => void;
  /** Joins the end of the heading's actions, after the game's own. */
  actionsEnd?: ReactNode;
  /** The full page's context column: the player's notes. Outside the editable layout. */
  aside?: ReactNode;
}) {
  const { game } = entry;
  const [managingEvents, setManagingEvents] = useState(false);
  const [eventsMounted, setEventsMounted] = useState(false);
  if (managingEvents && !eventsMounted) setEventsMounted(true);
  const closeEventsPanel = useCallback(() => setEventsMounted(false), []);
  const eventsPanelId = useId();
  const updateGame = useApp((store) => store.updateGame);
  const openSheet = useUI((store) => store.openSheet);
  const openSettings = () => openSheet({ kind: 'game', gameId: game.id });

  useBackShortcut(onBack);

  const derived = useDerived(now);
  const identityColors = useIdentityColors(state.games);
  const visualGame = { ...game, ...(identityColors[game.id] ?? {}) };
  const hidden = hiddenRows(game, state);
  const allChecklist = derived.checklistByGame.get(game.id) ?? [];
  const checklist = allChecklist.filter((item) => !hidden.has(`task:${item.taskId}`));
  const dailies = allChecklist.filter((item) => item.cadence === 'daily');
  const { resource: mainResource } = derived.primaryEnergy(game.id);
  const mainSnap = mainResource ? derived.snaps.get(mainResource.id) : undefined;
  const reading = buildReadingNote(mainResource, mainSnap, now, game.paused);

  const session = useSession((store) => store.session);
  const live =
    session && session.gameId === game.id && !game.paused && now - session.startedAt < SESSION_MAX_MS ? session : null;
  const need = live ? sessionNeed(state, game, live, now) : null;
  const sessionBar = live ? sessionResource(state, game.id) : undefined;
  const sessionActions = useMemo<GameControlActions>(
    () =>
      live
        ? {
            ...actions,
            setTaskDone: (...args) => {
              passSession(game.id, 'energy', 'reserve');
              actions.setTaskDone(...args);
            },
            setTaskCount: (...args) => {
              passSession(game.id, 'energy', 'reserve');
              actions.setTaskCount(...args);
            },
          }
        : actions,
    [actions, game.id, live],
  );

  const resources = (
    <ResourceControls
      game={visualGame}
      state={state}
      hidden={hidden}
      snaps={derived.snaps}
      now={now}
      actions={actions}
      reading={reading}
      session={need && sessionBar ? { resourceId: sessionBar.id, need, pulse: live?.nudged ?? false } : undefined}
    />
  );
  const tasks = <ChecklistControls game={visualGame} checklist={checklist} now={now} actions={sessionActions} />;
  const focus = layout === 'focus';
  const setProgress = (event: GameEvent, progress: EventProgress) =>
    useApp.getState().setEventProgress(event.id, progress);
  const events = !game.paused && !hidden.has('events') && (
    <EventStrip
      game={visualGame}
      events={resolveEvents(state)}
      now={now}
      onOpenEvent={onOpenEvent}
      onSetProgress={focus ? setProgress : undefined}
    />
  );

  return (
    <>
      {heading && (
        <GameControlsHeader
          game={visualGame}
          dailies={dailies}
          now={now}
          localTz={state.settings.localTz}
          onEdit={openSettings}
          onBack={onBack}
          urgent={!game.paused && entry.next != null && entry.next.at - now < 2 * 60 * 60_000}
          layout={layout}
          managingEvents={managingEvents}
          onToggleEvents={() => setManagingEvents((value) => !value)}
          eventsPanelId={eventsPanelId}
          actions={<LaunchButton game={game} />}
          actionsEnd={actionsEnd}
        />
      )}
      {game.paused && (
        <div className="relative z-10 mt-2 flex flex-wrap items-center gap-2">
          <p className="mr-auto text-meta text-muted">Paused</p>
          <Btn onClick={() => updateGame(game.id, { paused: false })}>Resume tracking</Btn>
        </div>
      )}
      <Reveal id={eventsPanelId} open={managingEvents} onClosed={closeEventsPanel}>
        {(managingEvents || eventsMounted) && (
          <GameEvents key={game.id} game={game} now={now} titled className="mt-4 border-y border-line-edge py-4" />
        )}
      </Reveal>
      <div
        className={`relative z-10 flex flex-1 flex-col ${game.paused ? 'opacity-50' : ''}`}
        data-session-need={need ?? undefined}
        data-session-pulse={(need && live?.nudged) || undefined}
      >
        {focus && split ? (
          <div className="game-track-grid" data-cols={columns}>
            <div className="game-track-energy focus-track min-w-0">{resources}</div>
            <div className="game-track-tasks min-w-0">{tasks}</div>
            <div className="game-track-side min-w-0">
              <div className="focus-events min-w-0">{events}</div>
              {aside && <div className="focus-context min-w-0">{aside}</div>}
            </div>
          </div>
        ) : focus ? (
          <div className="focus-bay-grid grid gap-x-8 gap-y-6" data-cols={columns} data-aside={aside ? '' : undefined}>
            <div className="focus-track min-w-0">
              {resources}
              {tasks}
            </div>
            <div className="focus-events min-w-0">{events}</div>
            {aside && <div className="focus-context min-w-0">{aside}</div>}
          </div>
        ) : (
          <>
            {resources}
            {tasks}
            {events}
          </>
        )}
      </div>
    </>
  );
}

/** Store-connected adapter used by ordinary cards. */
export function GameControls({
  entry,
  now,
  layout = 'card',
  actionsEnd,
}: {
  entry: GameUrgency;
  now: number;
  layout?: 'card' | 'focus';
  actionsEnd?: ReactNode;
}) {
  const state = useApp((s) => s.state);
  const setTaskDone = useApp((s) => s.setTaskDone);
  const restartTaskTimer = useApp((s) => s.restartTaskTimer);
  const advanceTaskTimer = useApp((s) => s.advanceTaskTimer);
  const setTaskCount = useApp((s) => s.setTaskCount);
  const setEnergy = useApp((s) => s.setEnergy);
  const adjustEnergy = useApp((s) => s.adjustEnergy);
  const actions = useMemo(
    () => ({ setTaskDone, restartTaskTimer, advanceTaskTimer, setTaskCount, setEnergy, adjustEnergy }),
    [adjustEnergy, advanceTaskTimer, restartTaskTimer, setEnergy, setTaskCount, setTaskDone],
  );
  const openSheet = useUI((store) => store.openSheet);
  const wideEnough = useMediaQuery('(min-width: 1500px)');
  return (
    <GameControlsView
      entry={entry}
      state={state}
      actions={actions}
      now={now}
      layout={layout}
      columns={wideEnough ? 2 : 1}
      onOpenEvent={(eventId) => openSheet({ kind: 'eventPeek', eventId })}
      actionsEnd={actionsEnd}
    />
  );
}
