import { memo, useMemo, type CSSProperties } from 'react';
import { DateTime } from 'luxon';
import { shownEnd, type Game, type GameEvent } from '@memoria/shared';
import { useUI } from '../../ui-store';
import { openGame } from '../../workspace-navigation';
import { gameServerLabel } from '../../server-choice';
import { legible } from '../../game-color';
import { useGround } from '../../theme';
import { collapsedSummary } from '../../timeline-window';
import { Pill } from '../primitives';
import { Btn, ServerChip, Tooltip } from '../ui';
import { GameLogo } from '../GameLogo';
import { CalendarBehindNote } from '../CalendarBehind';
import { useContextMenu } from '../workspace/ContextMenu';
import { groupPackedRows, LONG_NAME, packGame, pct, place, type BoardContext } from './layout';
import { MaintenanceBand, TimelineBar, TimelinePhoneItem } from './TimelineEventItems';

/** Pausing keeps the account visible without exposing any of its event rows. */
export function PausedTimelineGame({ game, now, onResume }: { game: Game; now: number; onResume: () => void }) {
  const ground = useGround();
  const server = gameServerLabel(game, now);
  const account = game.accountLabel?.trim();
  const label = `${game.name}${account ? `, ${account}` : ''}, ${server}`;
  return (
    <section
      data-paused-game={game.id}
      aria-label={`${label}: tracking paused`}
      className="relative z-20 flex min-h-11 items-center gap-3 py-2"
    >
      <GameLogo game={game} size={36} />
      <div className="min-w-0 flex-1">
        <h2 className="truncate text-body" style={{ color: legible(game.color, ground, 4.5) }}>
          {game.name}
        </h2>
        <div className="mt-1 flex min-w-0 items-center gap-2 text-caption text-muted">
          <ServerChip label={server} />
          {account && <span className="aside min-w-0 truncate">{account}</span>}
          <Pill variant="paused">Paused</Pill>
        </div>
      </div>
      <Btn className="shrink-0" aria-label={`Resume tracking for ${label}`} onClick={onResume}>
        Resume
      </Btn>
    </section>
  );
}

function PhoneEventRow({
  events,
  game,
  ink,
  board,
}: {
  events: GameEvent[];
  game: Game;
  ink: string;
  board: BoardContext;
}) {
  const multi = events.length > 1;
  return (
    <div className="tl-row tl-phone-row" data-multi={multi || undefined}>
      {events.map((ev, i) => (
        <TimelinePhoneItem key={ev.id} ev={ev} game={game} ink={ink} multi={multi} showRail={i === 0} {...board} />
      ))}
    </div>
  );
}

type LaneProps = BoardContext & {
  game: Game;
  ink: string;
  nameInk: string;
  events: GameEvent[];
  finishedHidden: number;
  open: boolean;
  onLaneOpen: (id: string, open: boolean) => void;
};

export const TimelineLane = memo(function TimelineLane({
  game,
  ink,
  nameInk,
  events,
  finishedHidden,
  open,
  onLaneOpen,
  ...board
}: LaneProps) {
  const onOpenChange = (next: boolean) => onLaneOpen(game.id, next);
  const { now, ws, we, trackPx, localTz, morning, compact, phone } = board;
  const server = gameServerLabel(game, now);
  const account = game.accountLabel?.trim();
  const countLine = `${events.length} ${events.length === 1 ? 'event' : 'events'}${account ? ` · ${account}` : ''}`;
  const shownName = compact || game.name.length > LONG_NAME ? game.short || game.name : game.name;
  const rows = useMemo(
    () => packGame(game, events, ws, we, trackPx, (ev) => shownEnd(ev.end, now, localTz, morning)),
    [game, events, ws, we, trackPx, now, localTz, morning],
  );
  const maintenance = events.filter((ev) => ev.type === 'maintenance');
  const contentId = `timeline-lane-${game.id}`;
  const groups = useMemo(() => groupPackedRows(rows), [rows]);

  // Folded phone lanes show the 3 soonest-ending rows directly rather than a miniature barcode.
  const peek = useMemo(() => {
    if (!phone || open) return { rows: [], moreCount: 0, moreSoonCount: 0 };
    const sorted = [...rows]
      .sort((a, b) => {
        const aOpen = a.events.some((ev) => !ev.done);
        const bOpen = b.events.some((ev) => !ev.done);
        if (aOpen !== bOpen) return aOpen ? -1 : 1;
        return Math.min(...a.events.map((ev) => ev.end)) - Math.min(...b.events.map((ev) => ev.end));
      })
      .slice(0, 3);
    const ids = new Set(sorted.flatMap((row) => row.events.map((ev) => ev.id)));
    const moreCount = Math.max(0, events.length - ids.size);
    const moreSoonCount =
      moreCount > 0
        ? events.filter((ev) => !ids.has(ev.id) && !ev.done && ev.end > now && ev.end - now <= 7 * 86_400_000).length
        : 0;
    return { rows: sorted, moreCount, moreSoonCount };
  }, [phone, open, rows, events, now]);

  const laneMenu = useContextMenu<HTMLButtonElement>(() => ({
    label: game.name,
    items: [
      { id: 'toggle', label: open ? 'Collapse lane' : 'Expand lane', onSelect: () => onOpenChange(!open) },
      { id: 'open', label: `Open ${game.name}`, onSelect: () => openGame(game.id) },
      { id: 'drawer', label: 'Open drawer', onSelect: () => useUI.getState().openDrawer(game.id) },
      {
        id: 'add',
        label: `Add event for ${game.short || game.name}`,
        onSelect: () => useUI.getState().openSheet({ kind: 'event', gameId: game.id }),
      },
    ],
  }));

  return (
    <section
      id={`timeline-game-${game.id}`}
      className="tl-game"
      data-lane={game.id}
      data-open={open || undefined}
      aria-label={`${game.name}${account ? `, ${account}` : ''}`}
      style={{ '--ink': ink } as CSSProperties}
    >
      <div className="tl-row tl-head">
        <h2 className="tl-label">
          <button
            type="button"
            className="tl-head-button"
            aria-expanded={open}
            aria-controls={contentId}
            onClick={() => onOpenChange(!open)}
            {...laneMenu}
          >
            <GameLogo game={game} size={compact ? 24 : 28} />
            <span className="tl-head-text">
              <Tooltip content={game.name}>
                <span className="tl-head-name" style={{ color: nameInk }}>
                  {shownName}
                </span>
              </Tooltip>{' '}
              <span className="tl-head-count numeral">{countLine}</span>
              {/* The name is the words on screen, so a voice user can say what they see. */}
              <span className="sr-only">
                , {shownName === game.name ? '' : `${game.name}, `}
                {server}
              </span>
            </span>
            <svg
              className="tl-chevron"
              viewBox="0 0 20 20"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.8"
              strokeLinecap="round"
              strokeLinejoin="round"
              aria-hidden
            >
              <path d="m5 8 5 5 5-5" />
            </svg>
          </button>
        </h2>
        {!compact && (
          <div className="tl-track" aria-hidden>
            {open &&
              maintenance.map((ev) => {
                const { left, width } = place(ev.start, ev.end, ws, we);
                const at = DateTime.fromMillis(ev.start, { zone: localTz });
                return (
                  <span
                    key={ev.id}
                    className="tl-maint-label"
                    data-side={ev.start >= now ? 'after' : 'before'}
                    style={{ left: pct(ev.start >= now ? left : left + width) }}
                  >
                    Maintenance {at.toFormat('ccc HH:mm')}
                  </span>
                );
              })}
          </div>
        )}
      </div>
      <div key={open ? 'open' : 'folded'} id={contentId} className="tl-content">
        <CalendarBehindNote gameId={game.id} now={now} className="tl-note" />
        {!open && !phone ? (
          <div className="tl-row tl-summary">
            <p className="tl-label tl-summary-text">{collapsedSummary(events, now, localTz, compact, morning)}</p>
            <div className="tl-track tl-density" aria-hidden>
              {rows.flatMap((row, index) =>
                row.events.map((ev) => {
                  const { left, width } = place(ev.start, shownEnd(ev.end, now, localTz, morning), ws, we);
                  return (
                    <i
                      key={ev.id}
                      style={{ left: pct(left), width: `max(${pct(width)}, 3px)`, top: (index % 4) * 5 + 6 }}
                    />
                  );
                }),
              )}
            </div>
          </div>
        ) : events.length === 0 ? (
          <p className="tl-note text-label text-muted">
            {finishedHidden > 0 ? `Nothing running. ${finishedHidden} finished hidden.` : 'No events in this window.'}
          </p>
        ) : !open ? (
          <div className="tl-rows tl-phone-peek">
            {peek.rows.map((row, index) => (
              <PhoneEventRow key={index} events={row.events} game={game} ink={ink} board={board} />
            ))}
            {peek.moreCount > 0 && (
              <button type="button" className="tl-show-more" onClick={() => onOpenChange(true)}>
                Show {peek.moreCount} more
                {peek.moreSoonCount > 0 && ` · ${peek.moreSoonCount} this week`}
              </button>
            )}
          </div>
        ) : (
          <div className="tl-rows">
            {groups.map((group) => (
              <div
                key={group.key}
                role="group"
                data-timeline-event-group={group.key}
                aria-label={`${group.label} timeline for ${game.name}`}
              >
                {phone && groups.length > 1 && group.key !== 'events' && (
                  <div className="tl-phone-group-label">{group.label}</div>
                )}
                {group.rows.map((row, index) =>
                  phone ? (
                    <PhoneEventRow key={index} events={row.events} game={game} ink={ink} board={board} />
                  ) : (
                    <div key={index} className="tl-row">
                      {!compact && <div className="tl-label tl-row-label">{row.label}</div>}
                      <div className="tl-track">
                        {row.events.map((ev) => (
                          <TimelineBar key={ev.id} ev={ev} game={game} ink={ink} {...board} />
                        ))}
                      </div>
                    </div>
                  ),
                )}
              </div>
            ))}
            {phone
              ? maintenance.map((ev) => <PhoneEventRow key={ev.id} events={[ev]} game={game} ink={ink} board={board} />)
              : maintenance.length > 0 && (
                  <div className="tl-bands">
                    {maintenance.map((ev) => (
                      <MaintenanceBand
                        key={ev.id}
                        ev={ev}
                        game={game}
                        ws={ws}
                        we={we}
                        localTz={localTz}
                        onOpenEvent={board.onOpenEvent}
                      />
                    ))}
                  </div>
                )}
          </div>
        )}
      </div>
    </section>
  );
});
