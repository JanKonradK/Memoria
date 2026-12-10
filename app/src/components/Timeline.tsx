import { useCallback, useMemo, useState } from 'react';
import { DateTime } from 'luxon';
import { morningOf, shownEnd, type GameEvent } from '@memoria/shared';
import { useApp } from '../store';
import { useElementWidth, useMediaQuery, useNow, useReducedMotion } from '../hooks';
import { useUI } from '../ui-store';
import { withUndo } from '../codes';
import { useFlip } from '../flip';
import { rosterGames, useIdentityColors } from './roster';
import { Btn, Page, Tooltip } from './ui';
import { RangeStepper, RangeSwitch, TimelineTools } from './TimelineTools';
import { CalendarToolbar } from './CalendarToolbar';
import { CalendarFeedStatus } from './CalendarFeedStatus';
import { GameScope } from './GameScope';
import { MonthView } from './calendar/MonthView';
import { GameScopeChip } from './workspace/GameScopeChip';
import { GameStrip } from './workspace/GameStrip';
import { PageBar, PageBarEnd, PageBarViews, PageTitle } from './shell/PageBar';
import { PinnedEvents } from './PinnedEvents';
import { assignGameInks, legible } from '../game-color';
import { useGround } from '../theme';
import { rangeWindow, timelineDays, type TimelineRangeKey } from '../timeline-window';
import { resolveEvents } from '../event-status';
import { ActiveNowChips } from './today/ActiveNow';
import {
  HOUR,
  MINUTE,
  OPEN_LANE_WITHIN,
  openEventInBacklog,
  pct,
  PHONE,
  place,
  STACKED,
  type BoardContext,
} from './timeline/layout';
import { useTimelineNavigation } from './timeline/useTimelineNavigation';
import { PausedTimelineGame, TimelineLane } from './timeline/TimelineLane';
import {
  TimelineFlatSection,
  TimelineLegend,
  TimelineOverlay,
  TimelineRuler,
  type FlatTimelineRow,
} from './timeline/TimelineBoardChrome';
import '../timeline.css';
import '../pinned.css';

/** The Calendar, on the minute clock unless given a fixed `now`. */
export function TimelinePage({ now: fixedNow }: { now?: number }) {
  const ticking = useNow(60_000);
  const now = fixedNow ?? ticking;
  const state = useApp((s) => s.state);
  const toggleEventDone = useApp((s) => s.toggleEventDone);
  const updateGame = useApp((s) => s.updateGame);
  const openSheet = useUI((s) => s.openSheet);
  const openDrawer = useUI((s) => s.openDrawer);
  const view = useUI((s) => s.timelineView) ?? 'lanes';
  const scopedGameId = useUI((s) => s.scopedGameId);
  const setScopedGameId = useUI((s) => s.setScopedGameId);
  const showFinished = useUI((s) => s.timelineShowFinished);
  const setShowFinished = useUI((s) => s.setTimelineShowFinished);
  const hidden = useUI((s) => s.timelineHiddenGameIds);
  const chosenRange = useUI((s) => s.timelineRange);
  const setRange = useUI((s) => s.setTimelineRange);
  const grouping = useUI((s) => s.timelineGrouping);
  const setGrouping = useUI((s) => s.setTimelineGrouping);

  const ground = useGround();
  const localTz = state.settings.localTz;
  const morning = morningOf(state.settings);
  const [trackRef, trackPx] = useElementWidth();
  // Latched when the page opens: turning or resizing the window never refolds the lanes.
  const [compactFirst] = useState(() => window.matchMedia(STACKED).matches);
  const [openedAt] = useState(() => Math.floor(now / MINUTE) * MINUTE);
  const reducedMotion = useReducedMotion();
  const compact = useMediaQuery(STACKED);
  const phone = useMediaQuery(PHONE);
  const range: TimelineRangeKey = chosenRange ?? (compact ? 'week' : 'month');
  const [filtersOpen, setFiltersOpen] = useState(false);
  // Ticked here, so they stay on their row, faded, until the page is left.
  const [justDone, setJustDone] = useState<ReadonlySet<string>>(new Set());

  const { weeks, step, showToday, boardRef, swipeHandlers, onWheel } = useTimelineNavigation(view, reducedMotion);

  const peekEvent = useCallback((event: GameEvent) => openSheet({ kind: 'eventPeek', eventId: event.id }), [openSheet]);
  const openEvent = useCallback(
    (event: GameEvent) => {
      if (event.type === 'banner') openDrawer(event.gameId, 'pulls');
      else if (event.type === 'maintenance' || event.type === 'livestream') peekEvent(event);
      else openEventInBacklog(event);
    },
    [openDrawer, peekEvent],
  );
  const toggleEvent = useCallback(
    (event: GameEvent) => {
      if (!event.done) setJustDone((current) => new Set(current).add(event.id));
      withUndo(event.done ? `${event.name} restored` : `${event.name} done`, () => toggleEventDone(event.id));
    },
    [toggleEventDone],
  );

  // The grid is rebuilt on the hour; countdowns and the now line move each minute.
  const hourBucket = Math.floor(now / HOUR);
  const minuteNow = Math.floor(now / MINUTE) * MINUTE;
  const { start: ws, end: we } = useMemo(
    () => rangeWindow(hourBucket * HOUR, localTz, range, weeks),
    [hourBucket, localTz, range, weeks],
  );
  const days = useMemo(() => timelineDays(ws, we, localTz), [ws, we, localTz]);

  const roster = useMemo(() => rosterGames(state.games), [state.games]);
  const scopedGame = scopedGameId ? roster.find((game) => game.id === scopedGameId) : undefined;
  const games = useMemo(
    () => (scopedGame ? [scopedGame] : roster.filter((game) => !hidden.includes(game.id))),
    [roster, scopedGame, hidden],
  );
  const shownGameIds = useMemo(() => new Set(games.map((game) => game.id)), [games]);
  const { events, eventsByGame } = useMemo(() => {
    const live = resolveEvents(state).filter((event) => !event.deleted);
    const open = new Set(games.filter((game) => !game.paused).map((game) => game.id));
    const byGame = new Map<string, GameEvent[]>();
    for (const event of live) {
      if (!open.has(event.gameId) || event.end <= ws || event.start >= we) continue;
      const list = byGame.get(event.gameId) ?? [];
      list.push(event);
      byGame.set(event.gameId, list);
    }
    return { events: live.filter((event) => open.has(event.gameId)), eventsByGame: byGame };
  }, [state, games, ws, we]);

  const laneInk = useMemo(() => assignGameInks(games, ground), [games, ground]);
  const identityColors = useIdentityColors(state.games);
  const isShown = useCallback(
    (event: GameEvent) => showFinished || (event.end > minuteNow && (!event.done || justDone.has(event.id))),
    [showFinished, minuteNow, justDone],
  );

  const [laneOpen, setLaneOpen] = useState<Record<string, boolean>>({});
  const onLaneOpen = useCallback((id: string, open: boolean) => setLaneOpen((c) => ({ ...c, [id]: open })), []);
  const resumeGame = (id: string) => {
    setLaneOpen((current) => ({ ...current, [id]: true }));
    updateGame(id, { paused: false });
    requestAnimationFrame(() => {
      const lane = document.getElementById(`timeline-game-${id}`);
      const row = [...document.querySelectorAll<HTMLElement>('[data-list-game]')].find(
        (n) => n.dataset.listGame === id,
      );
      const control =
        lane?.querySelector<HTMLButtonElement>('h2 button') ?? row?.querySelector<HTMLButtonElement>('.cal-row-main');
      (control ?? document.querySelector<HTMLElement>('.timeline-page h1'))?.focus();
    });
  };

  const pausedGames = useMemo(() => games.filter((game) => game.paused), [games]);
  const shownGames = useMemo(() => games.filter((game) => !game.paused), [games]);
  // Every lane's props, built once per change of what it draws, so memo(TimelineLane) stays warm.
  const laneProps = useMemo(() => {
    return new Map(
      shownGames.map((game) => {
        const colors = identityColors[game.id] ?? game;
        const inRange = eventsByGame.get(game.id) ?? [];
        const shown = inRange.filter(isShown);
        const ink = laneInk[game.id] ?? colors.color;
        const pressing = inRange.some(
          (ev) => ev.type !== 'maintenance' && !ev.done && ev.end > openedAt && ev.end - openedAt <= OPEN_LANE_WITHIN,
        );
        return [
          game.id,
          {
            game: { ...game, ...colors },
            shown,
            finishedHidden: inRange.length - shown.length,
            ink,
            nameInk: legible(ink, ground, 4.5),
            pressing,
            any: inRange.length > 0,
          },
        ] as const;
      }),
    );
  }, [shownGames, identityColors, eventsByGame, isShown, laneInk, ground, openedAt]);

  const isLaneOpen = (id: string) => {
    const lane = laneProps.get(id);
    return laneOpen[id] ?? (compactFirst ? Boolean(lane?.pressing) : Boolean(lane?.any));
  };

  const lanes = view === 'lanes';
  const visibleCount = (lanes ? [...eventsByGame.values()].flat() : events).filter(
    lanes ? isShown : (event) => showFinished || ((!event.done || justDone.has(event.id)) && event.end > now),
  ).length;

  const pausedRows = pausedGames.length > 0 && (
    <div className="mt-4 divide-y divide-line-hairline border-t border-line-edge">
      {pausedGames.map((game) => (
        <PausedTimelineGame
          key={game.id}
          game={{ ...game, ...identityColors[game.id] }}
          now={now}
          onResume={() => resumeGame(game.id)}
        />
      ))}
    </div>
  );

  const first = DateTime.fromMillis(ws, { zone: localTz });
  const last = DateTime.fromMillis(we - 1, { zone: localTz });
  const rangeLabel =
    first.month === last.month
      ? `${first.toFormat('d')}–${last.toFormat('d LLL')}`
      : `${first.toFormat('d LLL')} – ${last.toFormat('d LLL')}`;
  const nowInView = minuteNow >= ws && minuteNow < we;
  const nowLeft = place(ws, minuteNow, ws, we).width;

  const flatRows = useMemo<FlatTimelineRow[]>(() => {
    if (grouping !== 'ending') return [];
    const list: FlatTimelineRow[] = [];
    for (const { game, shown, ink, nameInk } of laneProps.values()) {
      for (const ev of shown) list.push({ ev, game, ink, nameInk });
    }
    const endOf = (ev: GameEvent) => shownEnd(ev.end, minuteNow, localTz, morning);
    list.sort((a, b) => endOf(a.ev) - endOf(b.ev) || a.ev.start - b.ev.start || a.ev.name.localeCompare(b.ev.name));
    return list;
  }, [grouping, laneProps, minuteNow, localTz, morning]);

  const stackedLanes = compact && grouping !== 'ending';
  const lanesRef = useFlip<HTMLDivElement>(
    '[data-lane]',
    (node) => node.dataset.lane ?? null,
    shownGames.map((game) => `${game.id}:${isLaneOpen(game.id) ? 1 : 0}`).join('|'),
  );

  const board: BoardContext = {
    now: minuteNow,
    ws,
    we,
    trackPx,
    localTz,
    morning,
    compact,
    phone,
    nowInView,
    nowLeft,
    onOpenEvent: openEvent,
    onToggleEvent: toggleEvent,
  };

  const scopeChip = <GameScopeChip value={scopedGame?.id ?? null} onChange={setScopedGameId} now={now} />;
  const stepper = lanes && <RangeStepper label={rangeLabel} onStep={step} onToday={showToday} atToday={weeks === 0} />;
  const addButton = (
    <Btn
      className="inline-flex items-center gap-1.5"
      data-icon-only={compact || undefined}
      aria-label="Add an event"
      onClick={() => openSheet({ kind: 'event' })}
    >
      <svg
        viewBox="0 0 20 20"
        fill="none"
        stroke="currentColor"
        strokeLinecap="round"
        className="icon h-4 w-4"
        aria-hidden
      >
        <path d="M10 4v12M4 10h12" />
      </svg>
      {!compact && <span className="calendar-add-label">Event</span>}
    </Btn>
  );
  const allPaused = games.length > 0 && games.every((game) => game.paused);

  return (
    <Page className="timeline-page">
      <PageBar className="calendar-bar">
        <PageTitle>Calendar</PageTitle>
        {!compact && scopeChip}
        {compact && (
          <PageBarEnd>
            {scopeChip}
            {!scopedGame && (
              <button
                type="button"
                className="calendar-tool"
                data-icon-only
                aria-label="Choose games"
                aria-expanded={filtersOpen}
                aria-controls="calendar-game-filter"
                onClick={() => setFiltersOpen((open) => !open)}
              >
                <svg
                  viewBox="0 0 20 20"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="1.6"
                  strokeLinecap="round"
                  className="icon h-5 w-5"
                  aria-hidden
                >
                  <path d="M3.5 5.5h13M6 10h8M8.5 14.5h3" />
                </svg>
              </button>
            )}
            {addButton}
          </PageBarEnd>
        )}
        <PageBarViews>
          <CalendarToolbar view={view} fill={compact} />
          {lanes && (
            <Tooltip content="Mix all games, ending soonest first">
              <button
                type="button"
                className="calendar-tool calendar-order-btn"
                aria-pressed={grouping === 'ending'}
                onClick={() => setGrouping(grouping === 'ending' ? 'game' : 'ending')}
              >
                Soonest
              </button>
            </Tooltip>
          )}
        </PageBarViews>
        {scopedGame ? null : compact ? (
          filtersOpen && <GameScope id="calendar-game-filter" className="calendar-games-panel" />
        ) : (
          <>
            <span className="calendar-bar-gap" aria-hidden />
            {lanes && <RangeSwitch range={range} onRange={setRange} />}
            {stepper}
            <TimelineTools showFinished={showFinished} onShowFinished={setShowFinished} />
            {addButton}
          </>
        )}
      </PageBar>
      {scopedGame && (
        <GameStrip
          gameId={scopedGame.id}
          now={now}
          onOpenDrawer={() => openDrawer(scopedGame.id)}
          onSwitchAccount={setScopedGameId}
        />
      )}
      <div className="timeline-caption flex flex-wrap items-center gap-x-3 gap-y-2 text-meta text-muted">
        <span>
          {visibleCount} {visibleCount === 1 ? 'event' : 'events'}
        </span>
        <CalendarFeedStatus />
        {pausedGames.length > 0 && <span>{pausedGames.length} paused</span>}
        {!compact && (
          <ActiveNowChips events={events} now={now} gameIds={shownGameIds} className="timeline-active-now-inline" />
        )}
        {!compact && !scopedGame && <GameScope className="timeline-caption-games" />}
        {compact && (
          <span className="calendar-caption-tools">
            {lanes && <span className="numeral text-fg-soft">{rangeLabel}</span>}
            {stepper}
            <TimelineTools compact showFinished={showFinished} onShowFinished={setShowFinished} />
          </span>
        )}
      </div>

      {compact && <ActiveNowChips events={events} now={now} gameIds={shownGameIds} className="timeline-active-now" />}
      <PinnedEvents events={events} games={games} now={now} onOpen={peekEvent} />

      {allPaused ? null : view === 'month' ? (
        <MonthView
          games={games}
          events={events}
          now={now}
          localTz={localTz}
          morning={morning}
          showFinished={showFinished}
          onOpenEvent={openEvent}
          onToggleEvent={toggleEvent}
        />
      ) : (
        <div
          ref={boardRef}
          className="timeline-board tl-board"
          data-compact={compact || undefined}
          data-phone={phone || undefined}
          data-grouping={grouping}
          data-range={range}
          {...(!phone ? swipeHandlers : {})}
          onWheel={onWheel}
        >
          <div className="tl-ruler" data-timeline-ruler {...(phone ? swipeHandlers : {})}>
            {!compact && <div className="tl-label" />}
            <div ref={trackRef} data-timeline-scale className="tl-track">
              <TimelineRuler
                days={days}
                ws={ws}
                we={we}
                now={minuteNow}
                localTz={localTz}
                trackPx={trackPx}
                compact={compact}
              />
              {phone && nowInView && (
                <span data-timeline-now className="tl-now tl-now-phone" style={{ left: pct(nowLeft) }} />
              )}
            </div>
          </div>
          <div className="tl-body" ref={stackedLanes ? lanesRef : undefined}>
            {!phone && <TimelineOverlay days={days} ws={ws} we={we} nowInView={nowInView} nowLeft={nowLeft} />}
            {shownGames.length === 0 && pausedGames.length === 0 && (
              <p className="py-8 text-center text-body text-dim">No events.</p>
            )}
            {grouping === 'ending'
              ? shownGames.length > 0 && <TimelineFlatSection rows={flatRows} board={board} />
              : shownGames.map((game) => {
                  const lane = laneProps.get(game.id)!;
                  return (
                    <TimelineLane
                      key={game.id}
                      game={lane.game}
                      ink={lane.ink}
                      nameInk={lane.nameInk}
                      events={lane.shown}
                      finishedHidden={lane.finishedHidden}
                      open={isLaneOpen(game.id)}
                      onLaneOpen={onLaneOpen}
                      {...board}
                    />
                  );
                })}
          </div>
          {!compact && <TimelineLegend />}
          {pausedRows}
        </div>
      )}
      {(!lanes || allPaused) && pausedRows}
    </Page>
  );
}
