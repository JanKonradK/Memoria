import { useState } from 'react';
import { DateTime } from 'luxon';
import { preTripBurnList, type AppState, type Game, type TodayPace } from '@memoria/shared';
import { useUI } from '../../ui-store';
import { openGame } from '../../workspace-navigation';
import { fmtDur } from '../../util';
import { Chevron, Popover } from '../primitives';
import { Btn, Segmented, Tooltip } from '../ui';

const PACE_LABELS: Record<Exclude<TodayPace, 'focus'>, string> = {
  full: 'Full',
  balanced: 'Balanced',
  minimum: 'Minimum',
};
const BUDGETS = [
  { value: 'all', label: 'All' },
  { value: '5', label: '5m' },
  { value: '15', label: '15m' },
  { value: '30', label: '30m' },
] as const;
type BudgetValue = (typeof BUDGETS)[number]['value'];

/** "Balanced", "Focus: HSR". */
export function paceLabel(pace: TodayPace, focus: Game | undefined): string {
  if (pace === 'focus') return focus ? `Focus: ${focus.short || focus.name}` : 'Focus';
  return PACE_LABELS[pace];
}

/** The Away part of the control's name: an offer, or how long it lasts. */
export function awayLabel(awayUntil: number | null, now: number, zone: string): string {
  if (awayUntil == null || awayUntil <= now) return 'Away…';
  return `Away until ${DateTime.fromMillis(awayUntil, { zone }).toFormat('ccc d LLL')}`;
}

/**
 * The pace (Full, Balanced, Minimum, Focus on one game), a Next-N budget, and
 * Away with what to burn before leaving. Full and All are the defaults, which
 * leave Today exactly as it is. The desktop popover and the phone's Today
 * options sheet both hold it; `fill` stretches its switches across a sheet.
 */
export function ModeOptions({
  state,
  now,
  games,
  fill = false,
}: {
  state: AppState;
  now: number;
  games: readonly Game[];
  fill?: boolean;
}) {
  const pace = useUI((ui) => ui.todayPace);
  const focusId = useUI((ui) => ui.todayFocusGameId);
  const budget = useUI((ui) => ui.todayBudgetMinutes);
  const awayUntil = useUI((ui) => ui.awayUntil);
  const zone = state.settings.localTz;
  const focus = games.find((game) => game.id === focusId);
  const away = awayUntil != null && awayUntil > now;
  const [date, setDate] = useState('');
  const pickedUntil = date ? DateTime.fromISO(date, { zone }).startOf('day').toMillis() : null;
  const burn = pickedUntil && pickedUntil > now ? preTripBurnList(state, now, pickedUntil) : null;
  const gameName = (id: string) => {
    const game = games.find((item) => item.id === id);
    return game ? game.short || game.name : '';
  };
  const back = () => {
    const ui = useUI.getState();
    ui.setAway(null);
    // Back from a trip, catch up first: the most urgent game's news.
    const first = games.find((game) => !game.paused);
    if (first) {
      ui.setGameTab('news');
      openGame(first.id);
    }
  };

  return (
    <div className="today-mode-body" data-fill={fill || undefined}>
      <span className="today-options-label">Pace</span>
      <Segmented
        ariaLabel="Pace"
        value={pace}
        layout={fill ? 'fill' : 'fit'}
        onChange={(next) => useUI.getState().setTodayPace(next)}
        options={[
          { value: 'full', label: 'Full' },
          { value: 'balanced', label: 'Balanced' },
          { value: 'minimum', label: 'Minimum' },
          { value: 'focus', label: 'Focus' },
        ]}
      />
      {pace === 'focus' && games.length > 0 && (
        <Segmented
          ariaLabel="Focus on"
          value={focus?.id ?? ''}
          layout={fill ? 'scroll' : 'fit'}
          onChange={(next) => useUI.getState().setTodayFocusGameId(next || null)}
          options={games.map((game) => ({ value: game.id, label: game.short || game.name }))}
        />
      )}
      <span className="today-options-label">Time</span>
      <Segmented<BudgetValue>
        ariaLabel="Time budget"
        value={budget == null ? 'all' : (String(budget) as BudgetValue)}
        layout={fill ? 'fill' : 'fit'}
        onChange={(next) =>
          useUI.getState().setTodayBudgetMinutes(next === 'all' ? null : (Number(next) as 5 | 15 | 30))
        }
        options={BUDGETS.map((item) => ({ value: item.value, label: item.label }))}
      />
      {away ? (
        <div className="today-mode-row">
          <span>{awayLabel(awayUntil, now, zone)}</span>
          <Btn size="sm" kind="primary" onClick={back}>
            I&apos;m back
          </Btn>
        </div>
      ) : (
        <div className="today-mode-away-form">
          <label className="today-mode-row">
            <span>Away until</span>
            <input
              type="date"
              className="today-mode-date"
              value={date}
              min={DateTime.fromMillis(now, { zone }).plus({ days: 1 }).toISODate() ?? undefined}
              onChange={(event) => setDate(event.target.value)}
            />
          </label>
          {burn && (
            <div aria-label="Before you go" role="group" className="today-mode-burn">
              {burn.energy.length === 0 && burn.events.length === 0 ? (
                <p className="text-caption text-muted">Nothing caps or ends while you are away.</p>
              ) : (
                <ul>
                  {burn.energy.map((item) => (
                    <li key={item.resourceId}>
                      {gameName(item.gameId)} {item.name}: spend <span className="numeral">{item.spendNeeded}</span>
                    </li>
                  ))}
                  {burn.events.map((item) => (
                    <li key={item.eventId}>
                      {gameName(item.gameId)} {item.name}: ends in{' '}
                      <span className="numeral">{fmtDur(item.end - now)}</span>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          )}
          <Btn
            size="sm"
            disabled={!pickedUntil || pickedUntil <= now}
            onClick={() => {
              if (pickedUntil) useUI.getState().setAway(pickedUntil, now);
              setDate('');
            }}
          >
            Start away
          </Btn>
        </div>
      )}
    </div>
  );
}

/** Today's one mode control on a wide window: the pace and Away behind one pill. */
export function ModeControl({ state, now, games }: { state: AppState; now: number; games: readonly Game[] }) {
  const pace = useUI((ui) => ui.todayPace);
  const focusId = useUI((ui) => ui.todayFocusGameId);
  const budget = useUI((ui) => ui.todayBudgetMinutes);
  const awayUntil = useUI((ui) => ui.awayUntil);
  const zone = state.settings.localTz;
  const focus = games.find((game) => game.id === focusId);
  const away = awayUntil != null && awayUntil > now;

  // The pace, then only what is on: a budget, Away. One chevron closes the pill.
  return (
    <Popover
      label="Today mode"
      align="end"
      className="today-mode-panel"
      trigger={(props) => (
        // The pill names the mode; when Away is on, the tip says until when, once.
        <Tooltip content={away ? awayLabel(awayUntil, now, zone) : undefined}>
          <button
            type="button"
            className="today-mode"
            data-pace={pace}
            data-away={away || undefined}
            aria-label={`Today mode: ${[paceLabel(pace, focus), budget != null ? `${budget}m` : '', away ? 'Away' : '']
              .filter(Boolean)
              .join(', ')}`}
            {...props}
          >
            <span>{paceLabel(pace, focus)}</span>
            {budget != null && <span className="today-mode-flag numeral"> · {budget}m</span>}
            {away && <span className="today-mode-away"> · Away</span>}
            <Chevron open={false} className="ws-scope-chevron text-muted" />
          </button>
        </Tooltip>
      )}
    >
      <ModeOptions state={state} now={now} games={games} />
    </Popover>
  );
}
