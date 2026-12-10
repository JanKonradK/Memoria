import { DateTime } from 'luxon';
import { type Game, type GameEvent } from '@memoria/shared';
import { openGame } from '../../workspace-navigation';
import { GameLogo } from '../GameLogo';
import { dayStyle, pct, type BoardContext } from './layout';
import { TimelineBar, TimelinePhoneItem } from './TimelineEventItems';

/** The day ruler: weekday and date, today raised, months named where they begin. */
export function TimelineRuler({
  days,
  ws,
  we,
  now,
  localTz,
  trackPx,
  compact,
}: {
  days: DateTime[];
  ws: number;
  we: number;
  now: number;
  localTz: string;
  trackPx: number;
  compact: boolean;
}) {
  const dayPx = days.length > 0 ? trackPx / days.length : 0;
  const today = DateTime.fromMillis(now, { zone: localTz }).toISODate();
  const sparse = dayPx > 0 && dayPx < 24;
  return (
    <div className="tl-days" aria-hidden>
      {days.map((day, index) => {
        const isToday = day.toISODate() === today;
        const named = !sparse || isToday || day.weekday === 1;
        return (
          <span
            key={day.toMillis()}
            data-timeline-tick
            className="tl-day"
            data-today={isToday || undefined}
            data-weekend={day.weekday >= 6 || undefined}
            style={dayStyle(day, ws, we)}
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

/** Weekend shading and the vertical now line behind desktop/tablet rows. */
export function TimelineOverlay({
  days,
  ws,
  we,
  nowInView,
  nowLeft,
}: {
  days: DateTime[];
  ws: number;
  we: number;
  nowInView: boolean;
  nowLeft: number;
}) {
  return (
    <div className="tl-overlay" aria-hidden>
      {days
        .filter((day) => day.weekday >= 6)
        .map((day) => (
          <span key={day.toMillis()} className="tl-weekend" style={dayStyle(day, ws, we)} />
        ))}
      {nowInView && <span data-timeline-now className="tl-now" style={{ left: pct(nowLeft) }} />}
    </div>
  );
}

export interface FlatTimelineRow {
  ev: GameEvent;
  game: Game;
  ink: string;
  nameInk: string;
}

/** All visible events across games, sorted by end time. */
export function TimelineFlatSection({ rows, board }: { rows: FlatTimelineRow[]; board: BoardContext }) {
  return (
    <section className="tl-flat" aria-label="All events sorted by end time">
      {rows.length === 0 ? (
        <p className="py-8 text-center text-body text-dim">No events in this window.</p>
      ) : (
        <div className="tl-rows">
          {rows.map(({ ev, game, ink, nameInk }, idx) =>
            board.phone ? (
              <div key={ev.id} className="tl-row tl-phone-row">
                <TimelinePhoneItem
                  ev={ev}
                  game={game}
                  ink={ink}
                  nameInk={nameInk}
                  showGame
                  multi={false}
                  showRail
                  {...board}
                />
              </div>
            ) : (
              <div key={ev.id} className="tl-row tl-flat-row">
                {!board.compact && (
                  <div className="tl-label tl-flat-label">
                    <button
                      type="button"
                      className="tl-flat-game"
                      data-repeat={(idx > 0 && rows[idx - 1]!.game.id === game.id) || undefined}
                      onClick={() => openGame(game.id)}
                    >
                      <GameLogo game={game} size={20} pulse={false} />
                      <span style={{ color: nameInk }}>{game.short || game.name}</span>
                    </button>
                  </div>
                )}
                <div className="tl-track">
                  <TimelineBar ev={ev} game={game} ink={ink} flat {...board} />
                </div>
              </div>
            ),
          )}
        </div>
      )}
    </section>
  );
}

export function TimelineLegend() {
  return (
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
  );
}
