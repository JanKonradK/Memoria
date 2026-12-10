import { DateTime } from 'luxon';
import { eventRef, isPredictedWindow, packSpans, shownEnd, type Game, type GameEvent } from '@memoria/shared';
import { groupGameEvents } from '../../event-category';
import { calendarSchedule } from '../../event-schedule';
import { type BarTone } from '../../timeline-window';
import { useUI } from '../../ui-store';

export const HOUR = 3_600_000;
export const MINUTE = 60_000;
/** Narrowest drawn bar so short updates keep their hit area. */
export const MIN_BAR_PX = 28;
/** Below this width, countdown text moves to screen-reader-only. */
export const COUNTDOWN_ROOM_PX = 96;
/** Gap between pill-ended bars sharing a row. */
export const ROW_GAP_PX = 6;
/** Rough caption glyph width for reserving a milestone label on its row. */
export const LABEL_CHAR_PX = 7.2;
/** Above this length, the label column uses the game's short name. */
export const LONG_NAME = 20;
export const PHONE = '(max-width: 767px)';
/** Matches timeline.css: narrow windows or upright coarse-pointer tablets. */
export const STACKED = '(max-width: 1023px), (orientation: portrait) and (pointer: coarse)';
/** A stacked lane auto-opens only for an unfinished event ending within 48h. */
export const OPEN_LANE_WITHIN = 48 * HOUR;

export const TONE: Record<BarTone, string> = {
  rose: 'var(--color-rose)',
  warn: 'var(--color-warn-fg)',
  muted: 'var(--color-muted)',
  ok: 'var(--color-ok-fg)',
};

export interface BoardContext {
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

export interface EventItemProps extends BoardContext {
  game: Game;
  ink: string;
  ev: GameEvent;
}

export interface PackedRow {
  group: string;
  label?: string;
  events: GameEvent[];
}

export interface RowGroup {
  key: string;
  label: string;
  rows: PackedRow[];
}

/** Where a span sits on the track, as percentages, clipped to the range. */
export function place(start: number, end: number, ws: number, we: number) {
  const span = we - ws;
  if (!(span > 0)) return { left: 0, width: 0 };
  const left = (Math.max(start, ws) - ws) / span;
  const right = (Math.min(end, we) - ws) / span;
  return { left: left * 100, width: Math.max(0, right - left) * 100 };
}

export const pct = (value: number) => `${value.toFixed(3)}%`;

export function dayStyle(day: DateTime, ws: number, we: number) {
  const { left, width } = place(day.toMillis(), day.plus({ days: 1 }).toMillis(), ws, we);
  return { left: pct(left), width: pct(width) };
}

export function scheduleText(ev: GameEvent, localTz: string): string {
  const calendar = calendarSchedule(ev);
  if (calendar) return calendar.description;
  const start = DateTime.fromMillis(ev.start, { zone: localTz });
  const end = DateTime.fromMillis(ev.end, { zone: localTz });
  return `Starts ${start.toFormat('d LLL yyyy HH:mm')}. Ends ${end.toFormat('d LLL yyyy HH:mm')}. Dates in ${localTz}.`;
}

export function phoneScheduleLine(
  ev: GameEvent,
  now: number,
  localTz: string,
  morning: number,
  cutStart: boolean,
  cutEnd: boolean,
): string {
  if (isPredictedWindow(ev)) return 'Predicted window';
  const start = DateTime.fromMillis(ev.start, { zone: localTz });
  const end = DateTime.fromMillis(ev.end, { zone: localTz });
  if (ev.type === 'livestream') return start.toFormat('ccc d LLL · HH:mm');
  if (ev.start > now) return `Starts ${start.toFormat('ccc d LLL · HH:mm')}`;
  if (shownEnd(ev.end, now, localTz, morning) < ev.end) return `Ends ${end.toFormat('ccc d · HH:mm')}`;
  if (!cutStart && !cutEnd) return `${start.toFormat('ccc d')} – ${end.toFormat('ccc d LLL · HH:mm')}`;
  return `Ends ${end.toFormat('ccc d LLL · HH:mm')}`;
}

/** Shared geometry and display flags for both Gantt bars and phone event rows. */
export function barMetrics(ev: GameEvent, now: number, ws: number, we: number, localTz: string, morning: number) {
  const end = shownEnd(ev.end, now, localTz, morning);
  const { left, width } = place(ev.start, end, ws, we);
  return {
    end,
    overnight: end < ev.end,
    left,
    width,
    predicted: isPredictedWindow(ev),
    stream: ev.type === 'livestream',
    maint: ev.type === 'maintenance',
    cutStart: ev.start < ws,
    cutEnd: end > we,
    cleanName: ev.name.replace(/\s*—\s*predicted window/i, ''),
    description: scheduleText(ev, localTz),
  };
}

export type BarMetrics = ReturnType<typeof barMetrics>;

export function openEventInBacklog(ev: GameEvent) {
  const ui = useUI.getState();
  if (ev.category === 'miliastra') ui.setShowMiliastra(true);
  ui.openBacklog({ gameId: ev.gameId, preset: 'all', focusRef: eventRef(ev) });
}

/**
 * Pack one game's non-maintenance events into rows: banners on rows of their own,
 * non-overlapping events sharing a row. Maintenance is drawn across rows instead.
 */
export function packGame(
  game: Game,
  events: GameEvent[],
  ws: number,
  we: number,
  trackPx: number,
  endOf: (ev: GameEvent) => number,
): PackedRow[] {
  const msPerPx = trackPx > 0 ? (we - ws) / trackPx : 0;
  const reach = (ev: GameEvent) =>
    (ev.type === 'livestream' && !isPredictedWindow(ev) ? 24 + ev.name.length * LABEL_CHAR_PX : MIN_BAR_PX) * msPerPx;
  const rows: PackedRow[] = [];
  const rowEvents = events.filter((ev) => ev.type !== 'maintenance');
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

export function groupPackedRows(rows: PackedRow[]): RowGroup[] {
  return rows.reduce<RowGroup[]>((list, row) => {
    const last = list.at(-1);
    if (last?.key === row.group) last.rows.push(row);
    else list.push({ key: row.group, label: row.label ?? 'Events', rows: [row] });
    return list;
  }, []);
}
