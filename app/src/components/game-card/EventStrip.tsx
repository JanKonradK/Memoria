import type { AppState, EventProgress, Game, GameEvent } from '@memoria/shared';
import { EVENT_PROGRESS_LABEL, EVENT_STEPS, eventPartsDone, eventProgress, nextEventProgress } from '@memoria/shared';
import { gameInk } from '../../game-color';
import { useGround } from '../../theme';
import { endTone, fmtDur } from '../../util';
import { groupGameEvents } from '../../event-category';
import { calendarSchedule } from '../../event-schedule';
import { SwipeRow } from '../../swipe-row';
import { EventTags } from '../EventTags';
import { PinMark } from '../EventPeek';
import { Pill } from '../primitives';
import { Tooltip } from '../ui';
import { BandRule, EventTick } from './shared';

/**
 * Active game windows grouped by category, plus the next upcoming window per section.
 * With `onSetProgress`, renders the game page's interactive event list with progress ticks.
 */
export function EventStrip({
  game,
  events: allEvents,
  now,
  onOpenEvent,
  onSetProgress,
  emptyLabel,
}: {
  game: Game;
  events: AppState['events'];
  now: number;
  onOpenEvent: (eventId: string, gameId: string) => void;
  /** Called with the event's new state when its tick is tapped. */
  onSetProgress?: (event: GameEvent, progress: EventProgress) => void;
  /** Said in place of the list when the game has nothing running or coming. */
  emptyLabel?: string;
}) {
  const ground = useGround();
  const ink = gameInk(game, ground);
  const mine = allEvents.filter((e) => !e.deleted && (onSetProgress || !e.done) && e.gameId === game.id);
  const sections = groupGameEvents(game, mine)
    .map((section) => {
      const active = section.events
        .filter((event) => event.start <= now && event.end > now)
        .sort((a, b) => a.end - b.end);
      const shown = onSetProgress
        ? [...active].sort(
            (a, b) =>
              Number(Boolean(b.pinned && !b.done)) - Number(Boolean(a.pinned && !a.done)) ||
              Number(Boolean(a.done)) - Number(Boolean(b.done)) ||
              a.end - b.end,
          )
        : section.key === 'events'
          ? [
              ...active.filter((event) => event.dailyTouch),
              ...active.filter((event) => !event.dailyTouch).slice(0, 4),
            ].sort((a, b) => a.end - b.end)
          : active;
      const next = section.events
        .filter((event) => event.start > now)
        .sort((a, b) => a.start - b.start)
        .slice(0, 1);
      return { ...section, events: [...shown, ...next] };
    })
    .filter((section) => section.events.length > 0);

  if (sections.length === 0) return emptyLabel ? <p className="aside py-2 text-meta text-muted">{emptyLabel}</p> : null;

  return (
    <div className="event-strip">
      {sections.map((section) => (
        <section
          key={section.key}
          className="mt-3 first:mt-0"
          aria-label={section.label === 'Events' ? `${game.name} events` : `${section.label} events for ${game.name}`}
        >
          <BandRule label={section.label} />
          <div className="mt-0.5 space-y-0.5">
            {section.events.map((ev) => {
              const calendar = calendarSchedule(ev);
              const open = (
                <button
                  key={ev.id}
                  type="button"
                  onClick={() => onOpenEvent(ev.id, game.id)}
                  className="flex min-h-11 w-full min-w-0 items-start gap-2 rounded-ui-md px-1.5 py-2 text-left text-body transition hover:bg-fill-2 fine:min-h-8 fine:items-center fine:py-0.5"
                >
                  <span className="flex min-w-0 flex-1 flex-wrap items-center gap-1.5 md:flex-nowrap">
                    <EventTags game={game} event={ev} />
                    {ev.dailyTouch && <Pill variant="warn">daily</Pill>}
                    {ev.pinned && <PinMark className="h-3.5 w-3.5" />}
                    <span
                      className={`w-full break-words md:w-auto md:truncate ${ev.done ? 'text-muted' : 'text-fg-soft'}`}
                    >
                      <span className="task-strike" data-done={Boolean(ev.done)}>
                        {ev.name}
                      </span>
                    </span>
                  </span>
                  <Tooltip content={calendar?.description ?? 'Time left'}>
                    {calendar ? (
                      <span className="ml-auto shrink-0 font-bold tabular-nums text-muted">{calendar.label}</span>
                    ) : ev.start > now ? (
                      <span className="ml-auto shrink-0 font-bold tabular-nums text-muted">
                        in {fmtDur(ev.start - now)}
                      </span>
                    ) : (
                      <span
                        className="ml-auto shrink-0 font-bold tabular-nums"
                        style={{ color: endTone(ev.end - now) }}
                      >
                        {fmtDur(ev.end - now)}
                      </span>
                    )}
                  </Tooltip>
                </button>
              );
              if (!onSetProgress) return open;
              const progress = eventProgress(ev);
              return (
                <SwipeRow
                  key={ev.id}
                  className="look-row"
                  ink={ink}
                  right={progress === 'done' ? null : { label: 'Done', run: () => onSetProgress(ev, 'done') }}
                  left={progress === 'none' ? null : { label: 'Not done', run: () => onSetProgress(ev, 'none') }}
                >
                  <div className="flex items-center gap-1">
                    {open}
                    <Tooltip
                      content={`${EVENT_PROGRESS_LABEL[progress]}. Tap for ${EVENT_PROGRESS_LABEL[nextEventProgress(ev)].toLowerCase()}.`}
                    >
                      <button
                        type="button"
                        role="checkbox"
                        aria-checked={progress === 'done' ? true : progress === 'partial' ? 'mixed' : false}
                        aria-label={`${ev.name}: done`}
                        onClick={() => onSetProgress(ev, nextEventProgress(ev))}
                        className="flex h-11 w-11 shrink-0 items-center justify-center rounded-ui-md transition hover:bg-fill-2 fine:h-8 fine:w-8"
                      >
                        <EventTick ticked={eventPartsDone(ev)} total={EVENT_STEPS} color={ink} />
                      </button>
                    </Tooltip>
                  </div>
                </SwipeRow>
              );
            })}
          </div>
        </section>
      ))}
    </div>
  );
}
