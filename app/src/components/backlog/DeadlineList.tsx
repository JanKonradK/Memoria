import { useCallback, useEffect, useRef, useState } from 'react';
import { DateTime } from 'luxon';
import { lastPlayDay, morningOf, shownEnd, type Game, type GameEvent } from '@memoria/shared';
import { useApp } from '../../store';
import { withUndo } from '../../codes';
import { fmtDur } from '../../util';
import { prefersReducedMotion } from '../../flip';
import { duration } from '../../motion';
import { Pill, Row, Section, Tick } from '../primitives';
import { NightMark } from '../NightMark';
import { togglePinned } from '../EventPeek';
import { useContextMenu } from '../workspace/ContextMenu';
import { openEventSheet } from './actions';
import { deadline, EMPTY, ENDING_SOON_MS, NOT_TODO } from './model';

function DeadlineRow(props: {
  event: GameEvent;
  game: Game;
  color: string;
  showGame: boolean;
  now: number;
  tz: string;
  morning: number;
  leaving: boolean;
  onOpen: () => void;
  onToggleDone: () => void;
  onEdit: () => void;
}) {
  const { event, game, color, showGame, now, tz, morning, leaving, onOpen, onToggleDone, onEdit } = props;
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

export function DeadlineList(props: {
  mode: 'ending-soon' | 'deadline';
  games: readonly Game[];
  events: readonly GameEvent[];
  now: number;
  inkOf: (game: Game) => string;
  onOpen: (gameId: string, ref: string) => void;
  refOf: (event: GameEvent) => string;
}) {
  const { mode, games, events, now, inkOf, onOpen, refOf } = props;
  const toggleEventDone = useApp((store) => store.toggleEventDone);
  const settings = useApp((store) => store.state.settings);
  const localTz = settings.localTz;
  const morning = morningOf(settings);
  const listRef = useRef<HTMLDivElement>(null);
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

  useEffect(() => {
    for (const id of leaving) if (events.find((event) => event.id === id)?.done !== true) settle(id);
  }, [events, leaving, settle]);

  const complete = (event: GameEvent) => {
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

  if (!open.length) {
    return (
      <p className="backlog-empty">
        {mode === 'ending-soon' ? 'Nothing ends in the next 14 days.' : 'No open deadlines.'}
      </p>
    );
  }

  const renderRow = (event: GameEvent) => {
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
        onEdit={() => openEventSheet(event.gameId, event.id)}
      />
    );
  };

  if (mode === 'ending-soon') {
    return (
      <div ref={listRef} tabIndex={-1} role="list" aria-label="Ending soon" className="backlog-deadlines">
        {open.map(renderRow)}
      </div>
    );
  }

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
              {list.map(renderRow)}
            </div>
          </Section>
        );
      })}
    </div>
  );
}
