import { useMemo } from 'react';
import { activePassiveBonuses, type GameEvent } from '@memoria/shared';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { fmtDur } from '../../util';

const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };

/** What a passive bonus changes, in two words, when its name says. */
export function bonusModifier(title: string): string {
  return /double|2x|2×|overflow/i.test(title) ? '2× drops' : 'Bonus';
}

/**
 * Passive bonuses running now (double drops), as chips beside Today's steps
 * and the Calendar: read, never ticked, so no checkbox and no step.
 */
export function ActiveNowChips({
  events,
  now,
  gameIds,
  className = '',
}: {
  events: readonly GameEvent[];
  now: number;
  /** Only these games; all when left out. */
  gameIds?: ReadonlySet<string>;
  className?: string;
}) {
  const items = useMemo(
    () => activePassiveBonuses(events, FEED, now).filter((item) => !gameIds || gameIds.has(item.gameId)),
    [events, now, gameIds],
  );
  if (!items.length) return null;
  return (
    <ul aria-label="Active now" className={`ws-active-now ${className}`} data-active-now>
      {items.map((item) => (
        <li key={item.eventId} className="ws-active-chip">
          <b>{bonusModifier(item.title)}</b>
          <span>{item.title}</span>
          <span className="ws-active-chip-left numeral">{fmtDur(item.end - now)}</span>
        </li>
      ))}
    </ul>
  );
}
