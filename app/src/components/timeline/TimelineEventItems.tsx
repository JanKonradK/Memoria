import { memo, useState, type CSSProperties } from 'react';
import { type Game, type GameEvent } from '@memoria/shared';
import { useUI } from '../../ui-store';
import { barCountdown, type BarTone } from '../../timeline-window';
import { Tooltip } from '../ui';
import { GameLogo } from '../GameLogo';
import { PinMark, togglePinned } from '../EventPeek';
import { NightMark } from '../NightMark';
import { EventTags } from '../EventTags';
import { useContextMenu, type ContextMenuEntry } from '../workspace/ContextMenu';
import {
  barMetrics,
  COUNTDOWN_ROOM_PX,
  LABEL_CHAR_PX,
  MIN_BAR_PX,
  openEventInBacklog,
  pct,
  phoneScheduleLine,
  place,
  scheduleText,
  TONE,
  type BarMetrics,
  type EventItemProps,
} from './layout';

function CheckIcon({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2.4" className={className} aria-hidden>
      <path d="m4.5 10.5 3.5 3.5 7.5-8" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

function EventCountdown({
  ev,
  countdown,
  m,
  localTz,
  className,
}: {
  ev: GameEvent;
  countdown: { label: string; tone: BarTone };
  m: BarMetrics;
  localTz: string;
  className: string;
}) {
  return (
    <span data-event-countdown className={className} style={{ '--tl-tone': TONE[countdown.tone] } as CSSProperties}>
      {m.overnight && !m.cutEnd && !m.predicted && !ev.done && <NightMark at={ev.end} tz={localTz} />}
      {m.predicted ? `≈${countdown.label}` : countdown.label}
    </span>
  );
}

function sharedRowAttrs(ev: GameEvent, m: BarMetrics) {
  return {
    'data-event-id': ev.id,
    'data-timeline-event-row': true,
    'data-done': ev.done || undefined,
    'data-predicted': m.predicted || undefined,
    'data-maint': m.maint || undefined,
    'data-cut-start': m.cutStart || undefined,
    'data-cut-end': m.cutEnd || undefined,
  };
}

function useEventContextMenu(ev: GameEvent, onToggleEvent: (event: GameEvent) => void) {
  return useContextMenu<HTMLDivElement>(() => {
    const ui = useUI.getState();
    const items: ContextMenuEntry[] = [];
    if (ev.type !== 'livestream' && ev.type !== 'maintenance') {
      items.push({ id: 'done', label: ev.done ? 'Restore' : 'Mark done', onSelect: () => onToggleEvent(ev) });
    }
    items.push(
      { id: 'pin', label: ev.pinned ? 'Unpin' : 'Pin to top', onSelect: () => togglePinned(ev) },
      { id: 'peek', label: 'Quick view', onSelect: () => ui.openSheet({ kind: 'eventPeek', eventId: ev.id }) },
    );
    if (ev.type === 'banner') {
      items.push({ id: 'pulls', label: 'Open Pulls', onSelect: () => ui.openDrawer(ev.gameId, 'pulls') });
    } else if (ev.type !== 'maintenance' && ev.type !== 'livestream') {
      items.push({ id: 'backlog', label: 'Open in Backlog', onSelect: () => openEventInBacklog(ev) });
    }
    items.push(
      { kind: 'separator', id: 'sep' },
      {
        id: 'edit',
        label: 'Edit event',
        onSelect: () => ui.openSheet({ kind: 'event', gameId: ev.gameId, eventId: ev.id }),
      },
    );
    return { label: ev.name, items };
  });
}

/** One event on a desktop/tablet Gantt row. */
export const TimelineBar = memo(function TimelineBar(props: EventItemProps & { flat?: boolean }) {
  const {
    ev,
    game,
    ink,
    flat = false,
    now,
    ws,
    we,
    trackPx,
    localTz,
    morning,
    compact,
    onOpenEvent,
    onToggleEvent,
  } = props;
  const m = barMetrics(ev, now, ws, we, localTz, morning);
  const countdown = barCountdown(ev, now, we, localTz, morning);
  const barMenu = useEventContextMenu(ev, onToggleEvent);
  const open = (
    <Tooltip content={`${ev.name}. ${m.description}`}>
      <button
        type="button"
        className="tl-open"
        onClick={() => onOpenEvent(ev)}
        aria-label={`Open ${game.name} event: ${ev.name}`}
        aria-description={m.description}
      />
    </Tooltip>
  );

  // A confirmed livestream is a moment, not a span: a diamond at its start.
  if (m.stream && !m.predicted) {
    return (
      <div
        data-event-id={ev.id}
        data-timeline-event-row
        className="tl-milestone"
        data-done={ev.done || undefined}
        style={{ left: pct(m.left), '--ink': ink } as CSSProperties}
        {...barMenu}
      >
        {open}
        <span data-event-bar aria-hidden className="tl-diamond" />
        <span data-event-title className="tl-milestone-name">
          {ev.name}
        </span>
        <span data-event-countdown className="sr-only">
          {countdown.label}
        </span>
      </div>
    );
  }

  const barPx = (m.width / 100) * trackPx;
  const nameEstimate = m.cleanName.length * LABEL_CHAR_PX + (ev.pinned ? 18 : 0);
  const spill = flat && !compact && barPx > 0 && barPx < Math.min(nameEstimate, 160) + 44;
  const spillSide = m.left + m.width > 70 ? 'before' : 'after';
  const titleNode = (
    <span className="tl-name">
      <EventTags
        game={game}
        event={ev}
        inherit
        availableWidth={spill ? 160 : Math.max(0, barPx - 70 - Math.min(nameEstimate, 120))}
      />
      {ev.pinned && <PinMark className="h-3.5 w-3.5 shrink-0" />}
      <span data-event-title className="min-w-0 truncate">
        {m.cleanName}
      </span>
    </span>
  );
  const countdownNode = (!compact || (countdown.tone !== 'muted' && !m.cutEnd) || ev.done) && (
    <EventCountdown
      ev={ev}
      countdown={countdown}
      m={m}
      localTz={localTz}
      className={`tl-left numeral ${!spill && barPx > 0 && barPx < COUNTDOWN_ROOM_PX ? 'sr-only' : ''}`}
    />
  );

  return (
    <div
      {...sharedRowAttrs(ev, m)}
      className="tl-bar"
      data-spill={spill || undefined}
      data-side={spill ? spillSide : undefined}
      style={{ left: pct(m.left), width: `max(${pct(m.width)}, ${MIN_BAR_PX}px)`, '--ink': ink } as CSSProperties}
      {...barMenu}
    >
      {open}
      <span data-event-bar data-pinned={ev.pinned || undefined} className="tl-face">
        {!compact && !m.maint && (
          <button
            type="button"
            className="tl-tick"
            aria-label={ev.done ? `Restore ${ev.name}` : `Mark ${ev.name} done`}
            onClick={() => onToggleEvent(ev)}
          >
            {ev.done && <CheckIcon />}
          </button>
        )}
        {m.predicted && m.stream && <span aria-hidden className="tl-diamond" />}
        {!spill && titleNode}
        {!spill && countdownNode}
      </span>
      {spill && (
        <span className="tl-spill" aria-hidden={false}>
          {titleNode}
          {countdownNode}
        </span>
      )}
    </div>
  );
});

/** One event inside a phone timeline row: 2 text lines, 44px tick, and a bottom span bar. */
export const TimelinePhoneItem = memo(function TimelinePhoneItem(
  props: EventItemProps & { multi: boolean; showRail: boolean; showGame?: boolean; nameInk?: string },
) {
  const {
    ev,
    game,
    ink,
    nameInk,
    showGame = false,
    now,
    ws,
    we,
    localTz,
    morning,
    nowInView,
    nowLeft,
    multi,
    showRail,
    onOpenEvent,
    onToggleEvent,
  } = props;
  const m = barMetrics(ev, now, ws, we, localTz, morning);
  const canTick = !m.stream && !m.maint;
  // Line 2 already carries the schedule date, so the right slot always shows the crisp countdown.
  const countdown = barCountdown(ev, now, Infinity, localTz, morning);
  const subline = phoneScheduleLine(ev, now, localTz, morning, m.cutStart, m.cutEnd);
  const barMenu = useEventContextMenu(ev, onToggleEvent);
  // The check pops only when it is ticked here, not when an already-done row first draws.
  const [doneBefore, setDoneBefore] = useState(Boolean(ev.done));
  const [justTicked, setJustTicked] = useState(false);
  if (doneBefore !== Boolean(ev.done)) {
    setDoneBefore(Boolean(ev.done));
    setJustTicked(Boolean(ev.done));
  }

  return (
    <div
      {...sharedRowAttrs(ev, m)}
      className="tl-phone-item"
      data-stream={m.stream && !m.predicted ? true : undefined}
      style={{ '--ink': ink } as CSSProperties}
      {...barMenu}
    >
      <div className="tl-phone-card" data-no-tick={!canTick || undefined}>
        <button
          type="button"
          className="tl-phone-open"
          onClick={() => onOpenEvent(ev)}
          aria-label={`Open ${game.name} event: ${ev.name}`}
          aria-description={m.description}
        />
        {canTick ? (
          <button
            type="button"
            className="tl-tick tl-phone-tick"
            aria-label={ev.done ? `Restore ${ev.name}` : `Mark ${ev.name} done`}
            onClick={() => onToggleEvent(ev)}
          >
            <span className="tl-phone-tick-ring" aria-hidden>
              {ev.done && <CheckIcon className={justTicked ? 'check-pop' : undefined} />}
            </span>
          </button>
        ) : (
          <span className="tl-phone-glyph" aria-hidden>
            {m.stream ? <span className="tl-diamond" /> : <span className="tl-phone-glyph-ring" />}
          </span>
        )}
        <div className="tl-phone-main">
          <div className="tl-phone-head">
            <span className="tl-phone-name">
              {ev.pinned && <PinMark className="h-3.5 w-3.5 shrink-0" />}
              <span data-event-title className="tl-phone-title">
                {m.cleanName}
              </span>
            </span>
            <EventCountdown
              ev={ev}
              countdown={countdown}
              m={m}
              localTz={localTz}
              className="tl-left tl-phone-cd numeral"
            />
          </div>
          <div className="tl-phone-sub">
            {showGame && (
              <span className="tl-phone-game">
                <GameLogo game={game} size={14} pulse={false} />
                <span style={nameInk ? { color: nameInk } : undefined}>{game.short || game.name}</span>
              </span>
            )}
            <span className="tl-phone-dates">{subline}</span>
            {!multi && <EventTags game={game} event={ev} inherit />}
            {ev.dailyTouch && !ev.done && <span className="tl-phone-extra">daily</span>}
          </div>
        </div>
      </div>
      <div className="tl-phone-bar-track" data-rail={showRail || undefined} aria-hidden>
        {showRail && nowInView && <span className="tl-phone-now" style={{ left: pct(nowLeft) }} />}
        {m.stream && !m.predicted ? (
          <span
            data-event-bar
            data-pinned={ev.pinned || undefined}
            className="tl-diamond tl-phone-diamond"
            style={{ left: pct(m.left) }}
          />
        ) : (
          <span
            data-event-bar
            data-pinned={ev.pinned || undefined}
            className="tl-phone-span"
            data-cut-start={m.cutStart || undefined}
            data-cut-end={m.cutEnd || undefined}
            data-predicted={m.predicted || undefined}
            data-maint={m.maint || undefined}
            style={{ left: pct(m.left), width: `max(${pct(m.width)}, 12px)` }}
          />
        )}
      </div>
    </div>
  );
});

/** Maintenance: a hatched band down every row of its game. */
export function MaintenanceBand({
  ev,
  game,
  ws,
  we,
  localTz,
  onOpenEvent,
}: {
  ev: GameEvent;
  game: Game;
  ws: number;
  we: number;
  localTz: string;
  onOpenEvent: (event: GameEvent) => void;
}) {
  const { left, width } = place(ev.start, ev.end, ws, we);
  const description = scheduleText(ev, localTz);
  return (
    <Tooltip content={`${ev.name}. ${description}`}>
      <button
        type="button"
        data-event-id={ev.id}
        data-timeline-event-row
        className="tl-maint"
        style={{ left: pct(left), width: `max(${pct(width)}, 6px)` }}
        onClick={() => onOpenEvent(ev)}
        aria-label={`Open ${game.name} event: ${ev.name}`}
        aria-description={description}
      >
        <span data-event-bar aria-hidden />
      </button>
    </Tooltip>
  );
}
