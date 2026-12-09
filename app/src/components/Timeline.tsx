import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent,
  type TouchEvent,
} from 'react';
import { DateTime } from 'luxon';
import {
  eventRef,
  isPredictedWindow,
  morningOf,
  packSpans,
  shownEnd,
  type Game,
  type GameEvent,
} from '@memoria/shared';
import { useApp } from '../store';
import { useElementWidth, useMediaQuery, useNow, useReducedMotion } from '../hooks';
import { useUI } from '../ui-store';
import { claimPointer, releasePointer } from '../gestures';
import { withUndo } from '../codes';
import { useFlip } from '../flip';
import { cssEasing, duration, easing } from '../motion';
import { Pill } from './primitives';
import { rosterGames, useIdentityColors } from './roster';
import { Btn, Page, ServerChip, Tooltip } from './ui';
import { GameLogo } from './GameLogo';
import { RangeStepper, RangeSwitch, TimelineTools } from './TimelineTools';
import { CalendarToolbar } from './CalendarToolbar';
import { CalendarFeedStatus } from './CalendarFeedStatus';
import { CalendarBehindNote } from './CalendarBehind';
import { GameScope } from './GameScope';
import { MonthView } from './calendar/MonthView';
import { openGame } from '../workspace-navigation';
import { GameScopeChip } from './workspace/GameScopeChip';
import { GameStrip } from './workspace/GameStrip';
import { useContextMenu, type ContextMenuEntry } from './workspace/ContextMenu';
import { PageBar, PageBarEnd, PageBarViews, PageTitle } from './shell/PageBar';
import { PinnedEvents } from './PinnedEvents';
import { PinMark, togglePinned } from './EventPeek';
import { NightMark } from './NightMark';
import { gameServerLabel } from '../server-choice';
import { assignGameInks, legible } from '../game-color';
import { useGround } from '../theme';
import { EventTags } from './EventTags';
import { groupGameEvents } from '../event-category';
import { calendarSchedule } from '../event-schedule';
import {
  barCountdown,
  collapsedSummary,
  rangeWindow,
  timelineDays,
  type BarTone,
  type TimelineRangeKey,
} from '../timeline-window';
import '../timeline.css';
import '../pinned.css';
import { resolveEvents } from '../event-status';
import { ActiveNowChips } from './today/ActiveNow';

const HOUR = 3_600_000;
const MINUTE = 60_000;
/** The narrowest a bar is drawn, so a short update stays a bar and keeps its hit area. */
const MIN_BAR_PX = 28;
/** A bar narrower than this shows its name and leaves the countdown to screen readers. */
const COUNTDOWN_ROOM_PX = 96;
/** Clear space kept between two pill-ended bars sharing a row. */
const ROW_GAP_PX = 6;
/** Rough caption-size glyph width, for reserving a milestone's label on its row. */
const LABEL_CHAR_PX = 7.2;
/** A game name longer than this gives way to its short name in the label column. */
const LONG_NAME = 20;
/** Leftward or rightward travel that counts as a swipe between weeks. */
const SWIPE_PX = 56;
/** Sideways wheel or trackpad travel that moves one week. */
const WHEEL_STEP_PX = 140;
/** After a wheel step, the wheel must rest this long before it can step again, so momentum moves one week. */
const WHEEL_IDLE_MS = 180;
/** The week swipe's own claim on a pointer, so it never releases another gesture's. */
const SWIPE_OWNER = Symbol('timeline-week-swipe');

/** Where a typed key is text, not a shortcut. */
function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    Boolean(target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"]'))
  );
}

const TONE: Record<BarTone, string> = {
  rose: 'var(--color-rose)',
  warn: 'var(--color-warn-fg)',
  muted: 'var(--color-muted)',
  ok: 'var(--color-ok-fg)',
};

/** Pausing keeps the account visible without exposing any of its event rows. */
function PausedTimelineGame({ game, now, onResume }: { game: Game; now: number; onResume: () => void }) {
  const ground = useGround();
  const server = gameServerLabel(game, now);
  const account = game.accountLabel?.trim();
  return (
    <section
      data-paused-game={game.id}
      aria-label={`${game.name}${account ? `, ${account}` : ''}, ${server}: tracking paused`}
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
      <Btn
        className="shrink-0"
        aria-label={`Resume tracking for ${game.name}${account ? `, ${account}` : ''}, ${server}`}
        onClick={onResume}
      >
        Resume
      </Btn>
    </section>
  );
}

/** When the Calendar uses the phone row renderer instead of a wide Gantt track. */
const PHONE = '(max-width: 767px)';
/** When the Calendar stacks: a narrow window, or a tablet held upright. Matches timeline.css. */
const STACKED = '(max-width: 1023px), (orientation: portrait) and (pointer: coarse)';
/** A stacked lane opens by itself only for something unfinished ending this soon. */
const OPEN_LANE_WITHIN = 48 * HOUR;
/** How far the board follows a sideways finger before letting go steps the week. */
const PAN_MAX_PX = 96;
const PAN_FOLLOW = 0.55;

/** Where a span sits on the track, as percentages, clipped to the range. */
function place(start: number, end: number, ws: number, we: number) {
  const span = we - ws;
  if (!(span > 0)) return { left: 0, width: 0 };
  const left = (Math.max(start, ws) - ws) / span;
  const right = (Math.min(end, we) - ws) / span;
  return { left: left * 100, width: Math.max(0, right - left) * 100 };
}

const pct = (value: number) => `${value.toFixed(3)}%`;

interface BoardProps {
  game: Game;
  ink: string;
  now: number;
  ws: number;
  we: number;
  trackPx: number;
  localTz: string;
  /** When the player's day begins: a bar ending in the small hours stops at midnight. */
  morning: number;
  compact: boolean;
  phone: boolean;
  nowInView: boolean;
  nowLeft: number;
  onOpenEvent: (event: GameEvent) => void;
  onToggleEvent: (event: GameEvent) => void;
}

function phoneScheduleLine(
  ev: GameEvent,
  now: number,
  localTz: string,
  morning: number,
  cutStart: boolean,
  cutEnd: boolean,
): string {
  const predicted = isPredictedWindow(ev);
  if (predicted) return 'Predicted window';
  const start = DateTime.fromMillis(ev.start, { zone: localTz });
  const end = DateTime.fromMillis(ev.end, { zone: localTz });
  if (ev.type === 'livestream') return start.toFormat('ccc d LLL · HH:mm');
  if (ev.start > now) return `Starts ${start.toFormat('ccc d LLL · HH:mm')}`;
  const overnight = shownEnd(ev.end, now, localTz, morning) < ev.end;
  if (overnight) return `Ends ${end.toFormat('ccc d · HH:mm')}`;
  if (!cutStart && !cutEnd) return `${start.toFormat('ccc d')} – ${end.toFormat('ccc d LLL · HH:mm')}`;
  return `Ends ${end.toFormat('ccc d LLL · HH:mm')}`;
}

function scheduleText(ev: GameEvent, localTz: string): string {
  const calendar = calendarSchedule(ev);
  if (calendar) return calendar.description;
  const start = DateTime.fromMillis(ev.start, { zone: localTz });
  const end = DateTime.fromMillis(ev.end, { zone: localTz });
  return `Starts ${start.toFormat('d LLL yyyy HH:mm')}. Ends ${end.toFormat('d LLL yyyy HH:mm')}. Dates in ${localTz}.`;
}

function useEventContextMenu(ev: GameEvent, onToggleEvent: (event: GameEvent) => void) {
  const stream = ev.type === 'livestream';
  return useContextMenu<HTMLDivElement>(() => {
    const ui = useUI.getState();
    const items: ContextMenuEntry[] = [];
    if (!stream && ev.type !== 'maintenance') {
      items.push({
        id: 'done',
        label: ev.done ? 'Restore' : 'Mark done',
        onSelect: () => onToggleEvent(ev),
      });
    }
    items.push(
      { id: 'pin', label: ev.pinned ? 'Unpin' : 'Pin to top', onSelect: () => togglePinned(ev) },
      {
        id: 'peek',
        label: 'Quick view',
        onSelect: () => ui.openSheet({ kind: 'eventPeek', eventId: ev.id }),
      },
    );
    if (ev.type === 'banner') {
      items.push({ id: 'pulls', label: 'Open Pulls', onSelect: () => ui.openDrawer(ev.gameId, 'pulls') });
    } else if (ev.type !== 'maintenance' && ev.type !== 'livestream') {
      items.push({
        id: 'backlog',
        label: 'Open in Backlog',
        onSelect: () => {
          if (ev.category === 'miliastra') ui.setShowMiliastra(true);
          ui.openBacklog({ gameId: ev.gameId, preset: 'all', focusRef: eventRef(ev) });
        },
      });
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

/**
 * One event on its row. The whole bar opens the quick view; the tick inside it
 * appears under the pointer or keyboard focus and marks the event done.
 */
const TimelineBar = memo(function TimelineBar({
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
}: BoardProps & { ev: GameEvent; flat?: boolean }) {
  // An end in the small hours stops the bar at the midnight before: that night is the last chance.
  const end = shownEnd(ev.end, now, localTz, morning);
  const overnight = end < ev.end;
  const { left, width } = place(ev.start, end, ws, we);
  const predicted = isPredictedWindow(ev);
  const stream = ev.type === 'livestream';
  const countdown = barCountdown(ev, now, we, localTz, morning);
  const description = scheduleText(ev, localTz);
  const barMenu = useEventContextMenu(ev, onToggleEvent);
  const open = (
    <Tooltip content={`${ev.name}. ${description}`}>
      <button
        type="button"
        className="tl-open"
        onClick={() => onOpenEvent(ev)}
        aria-label={`Open ${game.name} event: ${ev.name}`}
        aria-description={description}
      />
    </Tooltip>
  );

  // A confirmed livestream is a moment, not a span: a diamond at its start.
  if (stream && !predicted) {
    return (
      <div
        data-event-id={ev.id}
        data-timeline-event-row
        className="tl-milestone"
        data-done={ev.done || undefined}
        style={{ left: pct(left), '--ink': ink } as CSSProperties}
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

  const barPx = (width / 100) * trackPx;
  const cutStart = ev.start < ws;
  const cutEnd = end > we;
  const maint = ev.type === 'maintenance';
  const cleanName = ev.name.replace(/\s*—\s*predicted window/i, '');
  const nameEstimate = cleanName.length * 7.2 + (ev.pinned ? 18 : 0);
  const spill = flat && !compact && barPx > 0 && barPx < Math.min(nameEstimate, 160) + 44;
  const spillSide = left + width > 70 ? 'before' : 'after';
  const cdLabel = predicted ? `≈${countdown.label}` : countdown.label;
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
        {cleanName}
      </span>
    </span>
  );
  const countdownNode = (!compact || (countdown.tone !== 'muted' && !cutEnd) || ev.done) && (
    <span
      data-event-countdown
      className={`tl-left numeral ${!spill && barPx > 0 && barPx < COUNTDOWN_ROOM_PX ? 'sr-only' : ''}`}
      style={{ '--tl-tone': TONE[countdown.tone] } as CSSProperties}
    >
      {overnight && !cutEnd && !predicted && !ev.done && <NightMark at={ev.end} tz={localTz} />}
      {cdLabel}
    </span>
  );
  return (
    <div
      data-event-id={ev.id}
      data-timeline-event-row
      className="tl-bar"
      data-done={ev.done || undefined}
      data-predicted={predicted || undefined}
      data-maint={maint || undefined}
      data-cut-start={cutStart || undefined}
      data-cut-end={cutEnd || undefined}
      data-spill={spill || undefined}
      data-side={spill ? spillSide : undefined}
      style={
        {
          left: pct(left),
          width: `max(${pct(width)}, ${MIN_BAR_PX}px)`,
          '--ink': ink,
        } as CSSProperties
      }
      {...barMenu}
    >
      {open}
      <span data-event-bar data-pinned={ev.pinned || undefined} className="tl-face">
        {!compact && !maint && (
          <button
            type="button"
            className="tl-tick"
            aria-label={ev.done ? `Restore ${ev.name}` : `Mark ${ev.name} done`}
            onClick={() => onToggleEvent(ev)}
          >
            {ev.done && (
              <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="2.4" aria-hidden>
                <path d="m4.5 10.5 3.5 3.5 7.5-8" strokeLinecap="round" strokeLinejoin="round" />
              </svg>
            )}
          </button>
        )}
        {predicted && stream && <span aria-hidden className="tl-diamond" />}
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

/**
 * One event inside a phone timeline row: strictly 2 text lines (line 1: name + countdown,
 * line 2: game badge when ungrouped + dates + tags/extra info), in-place 44px tick, and
 * a bottom x-scaled span bar with circular start/end caps aligned to the sticky week ruler.
 */
const TimelinePhoneItem = memo(function TimelinePhoneItem({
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
}: BoardProps & { ev: GameEvent; multi: boolean; showRail: boolean; showGame?: boolean; nameInk?: string }) {
  const end = shownEnd(ev.end, now, localTz, morning);
  const overnight = end < ev.end;
  const { left, width } = place(ev.start, end, ws, we);
  const predicted = isPredictedWindow(ev);
  const stream = ev.type === 'livestream';
  const maint = ev.type === 'maintenance';
  const canTick = !stream && !maint;
  // Line 2 already carries the schedule date, so the right slot always shows the crisp countdown.
  const countdown = barCountdown(ev, now, Infinity, localTz, morning);
  const description = scheduleText(ev, localTz);
  const cutStart = ev.start < ws;
  const cutEnd = end > we;
  const subline = phoneScheduleLine(ev, now, localTz, morning, cutStart, cutEnd);
  const cleanName = ev.name.replace(/\s*—\s*predicted window/i, '');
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
      data-event-id={ev.id}
      data-timeline-event-row
      className="tl-phone-item"
      data-done={ev.done || undefined}
      data-predicted={predicted || undefined}
      data-cut-start={cutStart || undefined}
      data-cut-end={cutEnd || undefined}
      data-maint={maint || undefined}
      data-stream={stream && !predicted ? true : undefined}
      style={{ '--ink': ink } as CSSProperties}
      {...barMenu}
    >
      <div className="tl-phone-card" data-no-tick={!canTick || undefined}>
        <button
          type="button"
          className="tl-phone-open"
          onClick={() => onOpenEvent(ev)}
          aria-label={`Open ${game.name} event: ${ev.name}`}
          aria-description={description}
        />
        {canTick ? (
          <button
            type="button"
            className="tl-tick tl-phone-tick"
            aria-label={ev.done ? `Restore ${ev.name}` : `Mark ${ev.name} done`}
            onClick={() => onToggleEvent(ev)}
          >
            <span className="tl-phone-tick-ring" aria-hidden>
              {ev.done && (
                <svg
                  viewBox="0 0 20 20"
                  fill="none"
                  stroke="currentColor"
                  strokeWidth="2.4"
                  className={justTicked ? 'check-pop' : undefined}
                >
                  <path d="m4.5 10.5 3.5 3.5 7.5-8" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              )}
            </span>
          </button>
        ) : (
          <span className="tl-phone-glyph" aria-hidden>
            {stream ? <span className="tl-diamond" /> : <span className="tl-phone-glyph-ring" />}
          </span>
        )}
        <div className="tl-phone-main">
          <div className="tl-phone-head">
            <span className="tl-phone-name">
              {ev.pinned && <PinMark className="h-3.5 w-3.5 shrink-0" />}
              <span data-event-title className="tl-phone-title">
                {cleanName}
              </span>
            </span>
            <span
              data-event-countdown
              className="tl-left tl-phone-cd numeral"
              style={{ '--tl-tone': TONE[countdown.tone] } as CSSProperties}
            >
              {overnight && !cutEnd && !predicted && !ev.done && <NightMark at={ev.end} tz={localTz} />}
              {predicted ? `≈${countdown.label}` : countdown.label}
            </span>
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
        {stream && !predicted ? (
          <span
            data-event-bar
            data-pinned={ev.pinned || undefined}
            className="tl-diamond tl-phone-diamond"
            style={{ left: pct(left) }}
          />
        ) : (
          <span
            data-event-bar
            data-pinned={ev.pinned || undefined}
            className="tl-phone-span"
            data-cut-start={cutStart || undefined}
            data-cut-end={cutEnd || undefined}
            data-predicted={predicted || undefined}
            data-maint={maint || undefined}
            style={{ left: pct(left), width: `max(${pct(width)}, 12px)` }}
          />
        )}
      </div>
    </div>
  );
});

/** Maintenance: a hatched band down every row of its game. */
function MaintenanceBand({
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

type Row = { group: string; label?: string; events: GameEvent[] };

/**
 * Rows for one game: banners on rows of their own, everything else packed so
 * events that do not overlap share a row. Maintenance is not a row; it is
 * drawn across them.
 */
function packGame(
  game: Game,
  events: GameEvent[],
  ws: number,
  we: number,
  trackPx: number,
  endOf: (ev: GameEvent) => number,
): Row[] {
  const msPerPx = trackPx > 0 ? (we - ws) / trackPx : 0;
  const reach = (ev: GameEvent) => {
    const minPx = ev.type === 'livestream' && !isPredictedWindow(ev) ? 24 + ev.name.length * LABEL_CHAR_PX : MIN_BAR_PX;
    return minPx * msPerPx;
  };
  const rows: Row[] = [];
  const rowEvents = events.filter((ev) => ev.type !== 'maintenance');
  // Genshin already splits by world with banners last; every game gets the banner rows.
  const groups = [
    ...groupGameEvents(
      game,
      rowEvents.filter((ev) => ev.type !== 'banner'),
    ),
    { key: 'banners', label: 'Banners', events: rowEvents.filter((ev) => ev.type === 'banner') },
  ];
  const byId = new Map(events.map((ev) => [ev.id, ev]));
  for (const group of groups) {
    if (group.events.length === 0) continue;
    const spans = group.events.map((ev) => {
      const start = Math.max(ev.start, ws);
      return { id: ev.id, start, end: Math.max(Math.min(endOf(ev), we), start + reach(ev)) };
    });
    packSpans(spans, 0, ROW_GAP_PX * msPerPx).forEach((packed, index) =>
      rows.push({
        group: group.key,
        label: index === 0 && group.key !== 'events' ? group.label : undefined,
        events: packed.map((span) => byId.get(span.id)!),
      }),
    );
  }
  return rows;
}

const TimelineLane = memo(function TimelineLane({
  game,
  ink,
  nameInk,
  events,
  finishedHidden,
  open,
  onLaneOpen,
  ...board
}: BoardProps & {
  nameInk: string;
  /** Events this lane shows, already filtered for Show finished. */
  events: GameEvent[];
  /** Events in the range that Show finished is hiding. */
  finishedHidden: number;
  open: boolean;
  /** One stable callback for every lane, so folding one lane leaves the rest untouched. */
  onLaneOpen: (id: string, open: boolean) => void;
}) {
  const onOpenChange = (next: boolean) => onLaneOpen(game.id, next);
  const { now, ws, we, trackPx, localTz, morning, compact, phone } = board;
  const server = gameServerLabel(game, now);
  const account = game.accountLabel?.trim();
  const countText = `${events.length} ${events.length === 1 ? 'event' : 'events'}`;
  const countLine = `${countText}${account ? ` · ${account}` : ''}`;
  const shownName = compact || game.name.length > LONG_NAME ? game.short || game.name : game.name;
  const rows = useMemo(
    () => packGame(game, events, ws, we, trackPx, (ev) => shownEnd(ev.end, now, localTz, morning)),
    [game, events, ws, we, trackPx, now, localTz, morning],
  );
  const maintenance = events.filter((ev) => ev.type === 'maintenance');
  const contentId = `timeline-lane-${game.id}`;
  const summary = collapsedSummary(events, now, localTz, compact, morning);
  const groups = rows.reduce<{ key: string; label: string; rows: Row[] }[]>((list, row) => {
    const last = list.at(-1);
    if (last?.key === row.group) last.rows.push(row);
    else list.push({ key: row.group, label: row.label ?? 'Events', rows: [row] });
    return list;
  }, []);
  // Folded phone lanes show the 3 soonest-ending rows directly rather than a miniature barcode.
  const peekRows = useMemo(() => {
    if (!phone || open) return [];
    const byUrgency = [...rows].sort((a, b) => {
      const aOpen = a.events.some((ev) => !ev.done);
      const bOpen = b.events.some((ev) => !ev.done);
      if (aOpen !== bOpen) return aOpen ? -1 : 1;
      const aEnd = Math.min(...a.events.map((ev) => ev.end));
      const bEnd = Math.min(...b.events.map((ev) => ev.end));
      return aEnd - bEnd;
    });
    return byUrgency.slice(0, 3);
  }, [phone, open, rows]);
  const peekIds = useMemo(() => new Set(peekRows.flatMap((row) => row.events.map((ev) => ev.id))), [peekRows]);
  const peekCount = peekIds.size;
  const moreCount = Math.max(0, events.length - peekCount);
  const moreSoonCount = useMemo(
    () =>
      moreCount > 0
        ? events.filter((ev) => !peekIds.has(ev.id) && !ev.done && ev.end > now && ev.end - now <= 7 * 86_400_000)
            .length
        : 0,
    [events, moreCount, now, peekIds],
  );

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
                  // The label reads away from now, so the now line never runs through it.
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
        {!open ? (
          phone ? (
            events.length === 0 ? (
              <p className="tl-note text-label text-muted">
                {finishedHidden > 0
                  ? `Nothing running. ${finishedHidden} finished hidden.`
                  : 'No events in this window.'}
              </p>
            ) : (
              <div className="tl-rows tl-phone-peek">
                {peekRows.map((row, index) => (
                  <div key={index} className="tl-row tl-phone-row" data-multi={row.events.length > 1 || undefined}>
                    {row.events.map((ev, evIndex) => (
                      <TimelinePhoneItem
                        key={ev.id}
                        ev={ev}
                        game={game}
                        ink={ink}
                        multi={row.events.length > 1}
                        showRail={evIndex === 0}
                        {...board}
                      />
                    ))}
                  </div>
                ))}
                {moreCount > 0 && (
                  <button type="button" className="tl-show-more" onClick={() => onOpenChange(true)}>
                    Show {moreCount} more
                    {moreSoonCount > 0 && ` · ${moreSoonCount} this week`}
                  </button>
                )}
              </div>
            )
          ) : (
            <div className="tl-row tl-summary">
              <p className="tl-label tl-summary-text">{summary}</p>
              {/* The folded lane in miniature: where its events fall. Stacked, under its summary. */}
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
          )
        ) : events.length === 0 ? (
          <p className="tl-note text-label text-muted">
            {finishedHidden > 0 ? `Nothing running. ${finishedHidden} finished hidden.` : 'No events in this window.'}
          </p>
        ) : phone ? (
          <div className="tl-rows">
            {groups.map((group) => (
              <div
                key={group.key}
                role="group"
                data-timeline-event-group={group.key}
                aria-label={`${group.label} timeline for ${game.name}`}
              >
                {groups.length > 1 && group.key !== 'events' && (
                  <div className="tl-phone-group-label">{group.label}</div>
                )}
                {group.rows.map((row, index) => (
                  <div key={index} className="tl-row tl-phone-row" data-multi={row.events.length > 1 || undefined}>
                    {row.events.map((ev, evIndex) => (
                      <TimelinePhoneItem
                        key={ev.id}
                        ev={ev}
                        game={game}
                        ink={ink}
                        multi={row.events.length > 1}
                        showRail={evIndex === 0}
                        {...board}
                      />
                    ))}
                  </div>
                ))}
              </div>
            ))}
            {maintenance.map((ev) => (
              <div key={ev.id} className="tl-row tl-phone-row">
                <TimelinePhoneItem ev={ev} game={game} ink={ink} multi={false} showRail {...board} />
              </div>
            ))}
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
                {group.rows.map((row, index) => (
                  <div key={index} className="tl-row">
                    {!compact && <div className="tl-label tl-row-label">{row.label}</div>}
                    <div className="tl-track">
                      {row.events.map((ev) => (
                        <TimelineBar key={ev.id} ev={ev} game={game} ink={ink} {...board} />
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            ))}
            {maintenance.length > 0 && (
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

/** The day ruler: weekday and date, today raised, months named where they begin. */
function Ruler({
  ws,
  we,
  now,
  localTz,
  trackPx,
  compact,
}: {
  ws: number;
  we: number;
  now: number;
  localTz: string;
  trackPx: number;
  compact: boolean;
}) {
  const days = timelineDays(ws, we, localTz);
  const dayPx = days.length > 0 ? trackPx / days.length : 0;
  const today = DateTime.fromMillis(now, { zone: localTz }).toISODate();
  const sparse = dayPx > 0 && dayPx < 24;
  return (
    <div className="tl-days" aria-hidden>
      {days.map((day, index) => {
        const isToday = day.toISODate() === today;
        const weekend = day.weekday >= 6;
        const { left, width } = place(day.toMillis(), day.plus({ days: 1 }).toMillis(), ws, we);
        const named = !sparse || isToday || day.weekday === 1;
        return (
          <span
            key={day.toMillis()}
            data-timeline-tick
            className="tl-day"
            data-today={isToday || undefined}
            data-weekend={weekend || undefined}
            style={{ left: pct(left), width: pct(width) }}
          >
            {(index === 0 || day.day === 1) && <span className="tl-month">{day.toFormat('LLL')}</span>}
            {named && !sparse && (
              <span className="tl-weekday">{compact ? day.toFormat('ccc') : day.toFormat('ccccc')}</span>
            )}
            {named && <b className="numeral">{day.day}</b>}
          </span>
        );
      })}
    </div>
  );
}

/** The Calendar, on the minute clock unless given a fixed `now`. */
export function TimelinePage({ now: fixedNow }: { now?: number }) {
  const ticking = useNow(60_000);
  const now = fixedNow ?? ticking;
  const state = useApp((s) => s.state);
  const toggleEventDone = useApp((s) => s.toggleEventDone);
  const updateGame = useApp((s) => s.updateGame);
  const openSheet = useUI((s) => s.openSheet);
  const ground = useGround();
  const localTz = state.settings.localTz;
  const morning = morningOf(state.settings);
  const [trackRef, trackPx] = useElementWidth();
  // Latched when the page opens: turning or resizing the window never refolds the lanes.
  const [compactFirst] = useState(() => window.matchMedia(STACKED).matches);
  const [openedAt] = useState(() => Math.floor(now / MINUTE) * MINUTE);
  const view = useUI((s) => s.timelineView) ?? 'lanes';
  const scopedGameId = useUI((s) => s.scopedGameId);
  const setScopedGameId = useUI((s) => s.setScopedGameId);
  const openDrawer = useUI((s) => s.openDrawer);
  const reducedMotion = useReducedMotion();
  // Narrow windows and upright touch screens stack names above their lanes and fold the bar's tools.
  const compact = useMediaQuery(STACKED);
  const phone = useMediaQuery(PHONE);
  const showFinished = useUI((s) => s.timelineShowFinished);
  const setShowFinished = useUI((s) => s.setTimelineShowFinished);
  const hidden = useUI((s) => s.timelineHiddenGameIds);
  const chosenRange = useUI((s) => s.timelineRange);
  const setRange = useUI((s) => s.setTimelineRange);
  const grouping = useUI((s) => s.timelineGrouping);
  const setGrouping = useUI((s) => s.setTimelineGrouping);
  const range: TimelineRangeKey = chosenRange ?? (compact ? 'week' : 'month');
  const [weeks, setWeeks] = useState(0);
  const [filtersOpen, setFiltersOpen] = useState(false);
  // Ticked here, so they stay on their row, faded, until the page is left.
  const [justDone, setJustDone] = useState<ReadonlySet<string>>(new Set());

  const peekEvent = useCallback((event: GameEvent) => openSheet({ kind: 'eventPeek', eventId: event.id }), [openSheet]);
  // A bar leads to where its work is: a banner to the game's pulls, anything
  // with steps to its branch in the Backlog. Maintenance and streams have
  // neither, so they keep the quick view.
  const openEvent = useCallback(
    (event: GameEvent) => {
      if (event.type === 'banner') openDrawer(event.gameId, 'pulls');
      else if (event.type === 'maintenance' || event.type === 'livestream') peekEvent(event);
      else {
        if (event.category === 'miliastra') useUI.getState().setShowMiliastra(true);
        useUI.getState().openBacklog({ gameId: event.gameId, preset: 'all', focusRef: eventRef(event) });
      }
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
  // One game in scope shows that game whatever the lanes hide; the hidden lanes stay as chosen.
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
    // The undeleted set the other views show, so every view counts the same events.
    return { events: live.filter((event) => open.has(event.gameId)), eventsByGame: byGame };
  }, [state, games, ws, we]);

  const laneInk = useMemo(() => assignGameInks(games, ground), [games, ground]);
  const identityColors = useIdentityColors(state.games);
  const isShown = useCallback(
    (event: GameEvent) => showFinished || (event.end > minuteNow && (!event.done || justDone.has(event.id))),
    [showFinished, minuteNow, justDone],
  );

  const [laneOpen, setLaneOpen] = useState<Record<string, boolean>>({});
  const onLaneOpen = useCallback(
    (id: string, open: boolean) => setLaneOpen((current) => ({ ...current, [id]: open })),
    [],
  );
  const resumeGame = (id: string) => {
    setLaneOpen((current) => ({ ...current, [id]: true }));
    updateGame(id, { paused: false });
    requestAnimationFrame(() => {
      const lane = document.getElementById(`timeline-game-${id}`);
      const row = [...document.querySelectorAll<HTMLElement>('[data-list-game]')].find(
        (node) => node.dataset.listGame === id,
      );
      const control =
        lane?.querySelector<HTMLButtonElement>('h2 button') ?? row?.querySelector<HTMLButtonElement>('.cal-row-main');
      (control ?? document.querySelector<HTMLElement>('.timeline-page h1'))?.focus();
    });
  };

  const pausedGames = useMemo(() => games.filter((game) => game.paused), [games]);
  const shownGames = useMemo(() => games.filter((game) => !game.paused), [games]);
  // Every lane's props, built once per change of what it draws, so memo(TimelineLane)
  // and its packed rows stay warm while another lane folds or the page re-renders.
  const laneProps = useMemo(() => {
    const map = new Map<
      string,
      {
        game: Game;
        shown: GameEvent[];
        finishedHidden: number;
        ink: string;
        nameInk: string;
        pressing: boolean;
        any: boolean;
      }
    >();
    for (const game of shownGames) {
      const colors = identityColors[game.id] ?? game;
      const inRange = eventsByGame.get(game.id) ?? [];
      const shown = inRange.filter(isShown);
      const ink = laneInk[game.id] ?? colors.color;
      // Stacked, a lane folds to its summary unless something unfinished ends within two days.
      const pressing = inRange.some(
        (ev) => ev.type !== 'maintenance' && !ev.done && ev.end > openedAt && ev.end - openedAt <= OPEN_LANE_WITHIN,
      );
      map.set(game.id, {
        game: { ...game, ...colors },
        shown,
        finishedHidden: inRange.length - shown.length,
        ink,
        nameInk: legible(ink, ground, 4.5),
        pressing,
        any: inRange.length > 0,
      });
    }
    return map;
  }, [shownGames, identityColors, eventsByGame, isShown, laneInk, ground, openedAt]);
  const isLaneOpen = (id: string) => {
    const lane = laneProps.get(id);
    return laneOpen[id] ?? (compactFirst ? Boolean(lane?.pressing) : Boolean(lane?.any));
  };
  const scopedEvents = view === 'lanes' ? [...eventsByGame.values()].flat() : events;
  const visibleCount = scopedEvents.filter(
    view === 'lanes'
      ? isShown
      : (event) => showFinished || ((!event.done || justDone.has(event.id)) && event.end > now),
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
  const step = useCallback((by: number) => setWeeks((current) => current + by), []);
  const nowInView = minuteNow >= ws && minuteNow < we;
  const lanes = view === 'lanes';

  // A phone swipes between weeks; a trackpad's sideways scroll does the same.
  // The finger drags the days with it (damped, on the compositor), and letting
  // go either steps the week or springs back.
  const swipe = useRef<{ x: number; y: number; panning: boolean } | null>(null);
  const wheel = useRef({ dx: 0, at: 0, locked: false, timer: 0 });
  useEffect(() => () => window.clearTimeout(wheel.current.timer), []);
  // Where a committed drag left the days, so the new week arrives from there, not from a jump.
  const arrivalFrom = useRef<string | null>(null);
  const settlePan = (board: HTMLElement, stepped: boolean) => {
    if (!('panning' in board.dataset)) return;
    const pan = board.style.getPropertyValue('--tl-pan').trim();
    delete board.dataset.panning;
    board.style.removeProperty('--tl-pan');
    // A step hands its offset to the week's arrival instead of springing back first.
    if (stepped) {
      arrivalFrom.current = pan || null;
      return;
    }
    board.dataset.panRelease = '';
    let timer = 0;
    const clear = (event?: TransitionEvent) => {
      if (event && event.propertyName !== 'translate') return;
      delete board.dataset.panRelease;
      board.removeEventListener('transitionend', clear);
      window.clearTimeout(timer);
    };
    board.addEventListener('transitionend', clear);
    timer = window.setTimeout(clear, duration.base * 1000 + 80);
  };

  const boardRef = useRef<HTMLDivElement>(null);
  // A new week arrives as one: tracks, weekend overlay and maintenance bands slide
  // in together from the side it came from (or from where the finger let go).
  const arrivals = useRef<Animation[]>([]);
  const arrivedWeeks = useRef(weeks);
  useLayoutEffect(() => {
    const before = arrivedWeeks.current;
    arrivedWeeks.current = weeks;
    const from = arrivalFrom.current;
    arrivalFrom.current = null;
    const board = boardRef.current;
    if (before === weeks || !board || reducedMotion) return;
    for (const running of arrivals.current) running.cancel();
    arrivals.current = [];
    const offset = from ?? `${weeks > before ? 0.75 : -0.75}rem`;
    for (const node of board.querySelectorAll<HTMLElement>('.tl-track, .tl-overlay, .tl-bands')) {
      if (typeof node.animate !== 'function') continue;
      arrivals.current.push(
        node.animate(
          [
            { translate: `${offset} 0`, opacity: 0.25 },
            { translate: 'none', opacity: 1 },
          ],
          {
            duration: duration[3] * 1000,
            easing: cssEasing(easing.enter),
          },
        ),
      );
    }
  }, [weeks, reducedMotion]);
  // Today always brings now back on screen: this week, any half-finished drag
  // let go, and the page back up to the days' ruler even when the dates were
  // already today's and only the page had scrolled away.
  const showToday = () => {
    setWeeks(0);
    if (boardRef.current) settlePan(boardRef.current, true);
    if (weeks === 0) arrivalFrom.current = null;
    if (window.scrollY > 0) window.scrollTo({ top: 0, behavior: reducedMotion ? 'auto' : 'smooth' });
  };
  const showTodayRef = useRef(showToday);
  useEffect(() => {
    showTodayRef.current = showToday;
  });
  // [ and ] step a week, T brings today back: never while typing, with a
  // modifier held, or over a sheet or dialog. Lanes only, where weeks are shown.
  useEffect(() => {
    if (view !== 'lanes') return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || event.defaultPrevented) return;
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (key !== '[' && key !== ']' && key !== 't') return;
      if (typingInto(event.target) || useUI.getState().sheet) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      if (key === 't') showTodayRef.current();
      else setWeeks((current) => current + (key === ']' ? 1 : -1));
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [view]);
  const swipeHandlers = {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      if (e.pointerType !== 'mouse' && e.isPrimary) claimPointer(e.pointerId, SWIPE_OWNER);
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => releasePointer(e.pointerId, SWIPE_OWNER),
    onPointerCancel: (e: PointerEvent<HTMLElement>) => releasePointer(e.pointerId, SWIPE_OWNER),
    onTouchStart: (e: TouchEvent<HTMLElement>) => {
      const touch = e.touches[0];
      swipe.current = touch && e.touches.length === 1 ? { x: touch.clientX, y: touch.clientY, panning: false } : null;
    },
    onTouchMove: (e: TouchEvent<HTMLElement>) => {
      const start = swipe.current;
      const touch = e.touches[0];
      const board = boardRef.current;
      if (!start || !touch || !board || reducedMotion) return;
      const dx = touch.clientX - start.x;
      const dy = touch.clientY - start.y;
      // Only a clearly sideways drag moves the days; anything else is the page scrolling.
      if (!start.panning && (Math.abs(dx) < 10 || Math.abs(dx) <= Math.abs(dy) * 1.5)) return;
      start.panning = true;
      board.dataset.panning = '';
      delete board.dataset.panRelease;
      board.style.setProperty('--tl-pan', `${Math.sign(dx) * Math.min(PAN_MAX_PX, Math.abs(dx) * PAN_FOLLOW)}px`);
    },
    onTouchEnd: (e: TouchEvent<HTMLElement>) => {
      const start = swipe.current;
      const touch = e.changedTouches[0];
      const board = boardRef.current;
      swipe.current = null;
      if (!start || !touch || !board) {
        if (board) settlePan(board, false);
        return;
      }
      const dx = touch.clientX - start.x;
      const dy = touch.clientY - start.y;
      const stepped = Math.abs(dx) >= SWIPE_PX && Math.abs(dx) > Math.abs(dy) * 1.5;
      settlePan(board, stepped);
      if (stepped) step(dx < 0 ? 1 : -1);
    },
    onTouchCancel: () => {
      swipe.current = null;
      if (boardRef.current) settlePan(boardRef.current, false);
    },
  };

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

  const nowLeft = place(ws, minuteNow, ws, we).width;
  const flatRows = useMemo(() => {
    if (grouping !== 'ending') return [];
    const list: Array<{ ev: GameEvent; game: Game; ink: string; nameInk: string }> = [];
    for (const game of shownGames) {
      const colors = identityColors[game.id] ?? game;
      const resolved = { ...game, ...colors };
      const ink = laneInk[game.id] ?? colors.color;
      const nameInk = legible(ink, ground, 4.5);
      for (const ev of eventsByGame.get(game.id) ?? []) {
        if (!isShown(ev)) continue;
        list.push({ ev, game: resolved, ink, nameInk });
      }
    }
    const endOf = (ev: GameEvent) => shownEnd(ev.end, minuteNow, localTz, morning);
    list.sort((a, b) => endOf(a.ev) - endOf(b.ev) || a.ev.start - b.ev.start || a.ev.name.localeCompare(b.ev.name));
    return list;
  }, [grouping, shownGames, identityColors, laneInk, ground, eventsByGame, isShown, minuteNow, localTz, morning]);
  // Stacked lanes glide when one folds or opens, so the lanes below move rather than jump.
  const stackedLanes = compact && grouping !== 'ending';
  const lanesRef = useFlip<HTMLDivElement>(
    '[data-lane]',
    (node) => node.dataset.lane ?? null,
    shownGames.map((game) => `${game.id}:${isLaneOpen(game.id) ? 1 : 0}`).join('|'),
  );

  return (
    <Page className="timeline-page">
      <PageBar className="calendar-bar">
        <PageTitle>Calendar</PageTitle>
        {!compact && <GameScopeChip value={scopedGame?.id ?? null} onChange={setScopedGameId} now={now} />}
        {compact ? (
          <PageBarEnd>
            <GameScopeChip value={scopedGame?.id ?? null} onChange={setScopedGameId} now={now} />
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
        ) : null}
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
            {lanes && <RangeStepper label={rangeLabel} onStep={step} onToday={showToday} atToday={weeks === 0} />}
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
            {lanes && <RangeStepper label={rangeLabel} onStep={step} onToday={showToday} atToday={weeks === 0} />}
            <TimelineTools compact showFinished={showFinished} onShowFinished={setShowFinished} />
          </span>
        )}
      </div>

      {compact && <ActiveNowChips events={events} now={now} gameIds={shownGameIds} className="timeline-active-now" />}
      <PinnedEvents events={events} games={games} now={now} onOpen={peekEvent} />

      {games.length > 0 && games.every((game) => game.paused) ? null : view === 'month' ? (
        <MonthView
          games={games}
          events={events}
          now={now}
          localTz={state.settings.localTz}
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
          // On wide/tablet screens sideways drag anywhere on the board steps weeks;
          // on phones it is scoped to the ruler so scrolling rows never pans sideways.
          {...(!phone ? swipeHandlers : {})}
          onWheel={(e) => {
            const state = wheel.current;
            // A trackpad's momentum keeps scrolling after the fingers lift: once a week
            // has stepped, the wheel has to rest before it can step again.
            if (state.locked) {
              window.clearTimeout(state.timer);
              state.timer = window.setTimeout(() => {
                state.locked = false;
                state.dx = 0;
              }, WHEEL_IDLE_MS);
              return;
            }
            if (Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
            if (e.timeStamp - state.at > 400) state.dx = 0;
            state.at = e.timeStamp;
            state.dx += e.deltaX;
            if (Math.abs(state.dx) < WHEEL_STEP_PX) return;
            step(state.dx > 0 ? 1 : -1);
            state.dx = 0;
            state.locked = true;
            state.timer = window.setTimeout(() => {
              state.locked = false;
            }, WHEEL_IDLE_MS);
          }}
        >
          <div className="tl-ruler" data-timeline-ruler {...(phone ? swipeHandlers : {})}>
            {!compact && <div className="tl-label" />}
            <div ref={trackRef} data-timeline-scale className="tl-track">
              <Ruler ws={ws} we={we} now={minuteNow} localTz={localTz} trackPx={trackPx} compact={compact} />
              {phone && nowInView && (
                <span data-timeline-now className="tl-now tl-now-phone" style={{ left: pct(nowLeft) }} />
              )}
            </div>
          </div>
          <div className="tl-body" ref={stackedLanes ? lanesRef : undefined}>
            {!phone && (
              <div className="tl-overlay" aria-hidden>
                {timelineDays(ws, we, localTz)
                  .filter((day) => day.weekday >= 6)
                  .map((day) => {
                    const { left, width } = place(day.toMillis(), day.plus({ days: 1 }).toMillis(), ws, we);
                    return (
                      <span
                        key={day.toMillis()}
                        className="tl-weekend"
                        style={{ left: pct(left), width: pct(width) }}
                      />
                    );
                  })}
                {nowInView && <span data-timeline-now className="tl-now" style={{ left: pct(nowLeft) }} />}
              </div>
            )}
            {shownGames.length === 0 && pausedGames.length === 0 && (
              <p className="py-8 text-center text-body text-dim">No events.</p>
            )}
            {grouping === 'ending'
              ? shownGames.length > 0 && (
                  <section className="tl-flat" aria-label="All events sorted by end time">
                    {flatRows.length === 0 ? (
                      <p className="py-8 text-center text-body text-dim">No events in this window.</p>
                    ) : phone ? (
                      <div className="tl-rows">
                        {flatRows.map(({ ev, game, ink, nameInk }) => (
                          <div key={ev.id} className="tl-row tl-phone-row">
                            <TimelinePhoneItem
                              ev={ev}
                              game={game}
                              ink={ink}
                              nameInk={nameInk}
                              showGame
                              multi={false}
                              showRail
                              now={minuteNow}
                              ws={ws}
                              we={we}
                              trackPx={trackPx}
                              localTz={localTz}
                              morning={morning}
                              compact={compact}
                              phone={phone}
                              nowInView={nowInView}
                              nowLeft={nowLeft}
                              onOpenEvent={openEvent}
                              onToggleEvent={toggleEvent}
                            />
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div className="tl-rows">
                        {flatRows.map(({ ev, game, ink, nameInk }, idx) => {
                          const repeat = idx > 0 && flatRows[idx - 1]!.game.id === game.id;
                          return (
                            <div key={ev.id} className="tl-row tl-flat-row">
                              {!compact && (
                                <div className="tl-label tl-flat-label">
                                  <button
                                    type="button"
                                    className="tl-flat-game"
                                    data-repeat={repeat || undefined}
                                    onClick={() => openGame(game.id)}
                                  >
                                    <GameLogo game={game} size={20} pulse={false} />
                                    <span style={{ color: nameInk }}>{game.short || game.name}</span>
                                  </button>
                                </div>
                              )}
                              <div className="tl-track">
                                <TimelineBar
                                  ev={ev}
                                  game={game}
                                  ink={ink}
                                  flat
                                  now={minuteNow}
                                  ws={ws}
                                  we={we}
                                  trackPx={trackPx}
                                  localTz={localTz}
                                  morning={morning}
                                  compact={compact}
                                  phone={phone}
                                  nowInView={nowInView}
                                  nowLeft={nowLeft}
                                  onOpenEvent={openEvent}
                                  onToggleEvent={toggleEvent}
                                />
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    )}
                  </section>
                )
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
                      now={minuteNow}
                      ws={ws}
                      we={we}
                      trackPx={trackPx}
                      localTz={localTz}
                      morning={morning}
                      compact={compact}
                      phone={phone}
                      nowInView={nowInView}
                      nowLeft={nowLeft}
                      onOpenEvent={openEvent}
                      onToggleEvent={toggleEvent}
                    />
                  );
                })}
          </div>
          {!compact && (
            <div className="tl-legend text-caption text-muted" aria-hidden>
              <span>
                <i className="tl-diamond" />
                Livestream
              </span>
              <span>
                <i className="tl-legend-predicted" />
                Predicted
              </span>
              <span>
                <i className="tl-legend-maint" />
                Maintenance
              </span>
              <span>
                <svg viewBox="0 0 16 16" aria-hidden className="night-mark">
                  <path d="M10.6 2.2a6 6 0 1 0 3.2 9.9A5 5 0 0 1 10.6 2.2Z" fill="currentColor" />
                </svg>
                Ends overnight
              </span>
            </div>
          )}
          {pausedRows}
        </div>
      )}
      {(view !== 'lanes' || games.every((game) => game.paused)) && pausedRows}
    </Page>
  );
}
