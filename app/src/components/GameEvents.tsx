import '../today.css';
import './game-tabs/game-tabs.css';
import { useMemo, useState } from 'react';
import { DateTime } from 'luxon';
import type { Game } from '@memoria/shared';
import { useApp } from '../store';
import { useShallow } from 'zustand/react/shallow';
import { useUI } from '../ui-store';
import { sortTimelineEvents } from '../timeline-sort';
import { groupGameEvents } from '../event-category';
import { calendarSchedule } from '../event-schedule';
import { fmtDur } from '../util';
import { SwipeRow } from '../swipe-row';
import { gameInk } from '../game-color';
import { useGround } from '../theme';
import { EventTags } from './EventTags';
import { CalendarBehindNote } from './CalendarBehind';
import { Btn, SearchInput, Segmented, Tooltip } from './ui';
import { resolveEvents } from '../event-status';

/** Every event of one game, to add, find and edit. It sits on the page, under one toolbar. */
export function GameEvents({
  game,
  now,
  onBeforeOpen,
  className = '',
  titled = false,
}: {
  game: Game;
  now: number;
  onBeforeOpen?: () => boolean | Promise<boolean>;
  className?: string;
  /** Show the Events heading; a game's Events tab already names it. */
  titled?: boolean;
}) {
  const state = useApp(
    useShallow((s) => ({ events: s.state.events, questMarks: s.state.questMarks, settings: s.state.settings })),
  );
  const setProgress = useApp((store) => store.setEventProgress);
  const minimal = useUI((store) => store.detail === 'minimal');
  const ground = useGround();
  const openSheet = useUI((store) => store.openSheet);
  const openEvent = async (eventId?: string) => {
    // A plain answer opens at once; only a confirmation that is asked for is waited on.
    const allowed = onBeforeOpen ? onBeforeOpen() : true;
    if (!(allowed instanceof Promise ? await allowed : allowed)) return;
    openSheet({ kind: 'event', gameId: game.id, ...(eventId ? { eventId } : {}) });
  };
  const [filter, setFilter] = useState('current');
  const [query, setQuery] = useState('');
  // Sorting follows the events; the clock and the filters only re-split what is already sorted.
  const { events: allEvents, questMarks } = state;
  const events = useMemo(
    () =>
      sortTimelineEvents(
        resolveEvents({ events: allEvents, questMarks }).filter((event) => event.gameId === game.id && !event.deleted),
      ),
    [allEvents, questMarks, game.id],
  );
  const match = query.trim().toLocaleLowerCase();
  const { finished, shown } = useMemo(() => {
    const isFinished = (event: (typeof events)[number]) => event.done || event.end <= now;
    return {
      finished: events.filter(isFinished).length,
      shown: events.filter(
        (event) =>
          (filter === 'all' || (filter === 'finished' ? isFinished(event) : !isFinished(event))) &&
          (!match || event.name.toLocaleLowerCase().includes(match)),
      ),
    };
  }, [events, now, filter, match]);
  const zone = state.settings.localTz;

  return (
    <section className={className} aria-label={`Events for ${game.name}`}>
      <h2 tabIndex={-1} className={titled ? 'mb-3 text-body font-semibold text-fg' : 'sr-only'}>
        Events
      </h2>
      <div className="game-events-bar">
        <Segmented
          ariaLabel="Game event status"
          value={filter}
          onChange={setFilter}
          options={[
            { value: 'current', label: `Current (${events.length - finished})` },
            { value: 'finished', label: `Finished (${finished})` },
            { value: 'all', label: `All (${events.length})` },
          ]}
        />
        {events.length > 0 && (
          <SearchInput
            aria-label="Find event"
            placeholder="Find event"
            containerClassName="game-events-search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        )}
        <Btn kind="primary" className="game-events-add" onClick={() => void openEvent()}>
          Add event
        </Btn>
      </div>
      <CalendarBehindNote gameId={game.id} now={now} className="mt-3" />
      <div className="mt-5">
        {shown.length === 0 ? (
          <p className="py-2 text-meta text-muted">
            {match
              ? 'No matches.'
              : filter === 'finished'
                ? 'No finished events.'
                : filter === 'current'
                  ? 'Nothing running or coming.'
                  : 'No events.'}
          </p>
        ) : (
          groupGameEvents(game, shown).map((group) => (
            <section key={group.key} className="mt-6 first:mt-0" aria-label={`${group.label} event management`}>
              <h3 className="tab-label">
                {group.label}
                <span className="tab-label-end numeral">{group.events.length}</span>
              </h3>
              <ul className="game-events-list">
                {group.events.map((event) => {
                  const calendar = calendarSchedule(event);
                  // Running or coming is said by its countdown; only an end needs a word.
                  const status = event.done ? 'Done' : event.end <= now ? 'Ended' : '';
                  const when = calendar
                    ? `${calendar.label} (${calendar.zone})`
                    : event.done || event.end <= now
                      ? `Ended ${DateTime.fromMillis(event.end, { zone }).toFormat('d LLL yyyy')}`
                      : event.start > now
                        ? `${minimal ? 'in' : 'Starts in'} ${fmtDur(event.start - now)}`
                        : minimal
                          ? fmtDur(event.end - now)
                          : `Ends in ${fmtDur(event.end - now)}`;
                  const mark = (to: 'done' | 'none') => () => setProgress(event.id, to);
                  const hasMeta = Boolean(status || event.dailyTouch || event.type !== 'event');
                  return (
                    <SwipeRow
                      as="li"
                      key={event.id}
                      className="look-row"
                      ink={gameInk(game, ground)}
                      right={event.done ? null : { label: 'Done', run: mark('done') }}
                      left={event.done ? { label: 'Not done', run: mark('none') } : null}
                    >
                      <button type="button" className="game-events-row" onClick={() => void openEvent(event.id)}>
                        <span className="min-w-0">
                          <span
                            className={`block break-words text-body font-semibold ${event.done ? 'text-muted' : 'text-fg-soft'}`}
                          >
                            <span className="sr-only">Edit {game.name} event:</span>{' '}
                            <span className="task-strike" data-done={Boolean(event.done)}>
                              {event.name}
                            </span>
                          </span>
                          {hasMeta && (
                            <span className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-label text-muted">
                              <EventTags game={game} event={event} />
                              {status && <span>{status}</span>}
                              {event.dailyTouch && <span>Daily check-in</span>}
                            </span>
                          )}
                        </span>
                        <span className="game-events-when numeral inline-flex items-center gap-1.5">
                          {!event.notify && (
                            <Tooltip content="Not on Today or in reminders">
                              <span
                                role="img"
                                aria-label="Not on Today or in reminders"
                                className="inline-flex items-center"
                              >
                                <svg
                                  viewBox="0 0 20 20"
                                  fill="none"
                                  stroke="currentColor"
                                  strokeWidth="1.6"
                                  className="h-4 w-4"
                                  aria-hidden
                                >
                                  <path
                                    d="M5.5 8.5a4.5 4.5 0 0 1 7.6-3.2M14.5 8.5c0 4 1.5 5.5 1.5 5.5H6M8.5 16.5a1.7 1.7 0 0 0 3 0M3.5 3.5l13 13"
                                    strokeLinecap="round"
                                    strokeLinejoin="round"
                                  />
                                </svg>
                              </span>
                            </Tooltip>
                          )}
                          {calendar ? (
                            when
                          ) : (
                            <Tooltip content={DateTime.fromMillis(event.end, { zone }).toFormat('d LLL yyyy, HH:mm')}>
                              <span>{when}</span>
                            </Tooltip>
                          )}
                        </span>
                        <svg
                          viewBox="0 0 20 20"
                          fill="none"
                          stroke="currentColor"
                          className="icon h-4 w-4 shrink-0 text-muted"
                          aria-hidden
                        >
                          <path
                            d="M13.3 3.7a1.7 1.7 0 0 1 2.4 2.4L7.4 14.4 4 15l.6-3.4z"
                            strokeLinecap="round"
                            strokeLinejoin="round"
                          />
                        </svg>
                      </button>
                    </SwipeRow>
                  );
                })}
              </ul>
            </section>
          ))
        )}
      </div>
    </section>
  );
}
