import { useState } from 'react';
import type { AppState, Game } from '@memoria/shared';
import { ALL_TODAY_WIDGETS, useUI } from '../../ui-store';
import { Disclosure } from '../Disclosure';
import { GameLogo } from '../GameLogo';
import { Sheet } from '../Sheet';
import { Segmented } from '../ui';
import { useIdentityColors } from '../roster';
import { GameScopeChip } from '../workspace/GameScopeChip';
import { ModeOptions, paceLabel } from './ModeControl';
import { WidgetOptions } from './WidgetPicker';

/**
 * A phone's Today bar is one row: the title, and this one button. It names
 * the view it shows, wears the scoped game's portrait, and dots itself while
 * a filter is off its default. Pressed, it opens one sheet with the view, the
 * games shown, the pace, the time budget, Away and the pinboard's widgets.
 */
export function TodayOptions({
  state,
  now,
  games,
  scopedGame,
  onScope,
}: {
  state: AppState;
  now: number;
  /** The games the pace can focus on, most urgent first. */
  games: readonly Game[];
  scopedGame: Game | undefined;
  onScope: (gameId: string | null) => void;
}) {
  const [open, setOpen] = useState(false);
  const [widgetsOpen, setWidgetsOpen] = useState(false);
  const view = useUI((ui) => ui.todayView);
  const setView = useUI((ui) => ui.setTodayView);
  const tabOrder = useUI((ui) => ui.todayTabOrder);
  const setTabOrder = useUI((ui) => ui.setTodayTabOrder);
  const pace = useUI((ui) => ui.todayPace);
  const focusId = useUI((ui) => ui.todayFocusGameId);
  const budget = useUI((ui) => ui.todayBudgetMinutes);
  const awayUntil = useUI((ui) => ui.awayUntil);
  const pinned = useUI((ui) => ui.todayWidgets);
  const colors = useIdentityColors(state.games);
  const viewName = view === 'steps' ? 'Steps' : 'Games';
  const focus = games.find((game) => game.id === focusId);
  // Every filter off its default, in words, for the button's name.
  const active = [
    scopedGame?.name,
    pace !== 'full' && paceLabel(pace, focus),
    budget != null && `${budget} minutes`,
    awayUntil != null && awayUntil > now && 'Away',
  ].filter((item): item is string => Boolean(item));

  return (
    <>
      <button
        type="button"
        className="today-options-btn"
        data-view={view}
        data-active={active.length > 0 || undefined}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Today options: ${viewName}${active.length > 0 ? `, ${active.join(', ')}` : ''}`}
        onClick={() => setOpen(true)}
      >
        {scopedGame ? (
          <GameLogo game={{ ...scopedGame, ...colors[scopedGame.id] }} size={20} />
        ) : (
          <svg
            viewBox="0 0 16 16"
            aria-hidden
            className="today-options-icon"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.6"
            strokeLinecap="round"
          >
            <path d="M2.5 4.5h6M11.5 4.5h2M2.5 11.5h2M7.5 11.5h6" />
            <circle cx="10" cy="4.5" r="1.5" />
            <circle cx="6" cy="11.5" r="1.5" />
          </svg>
        )}
        <span>{viewName}</span>
        {active.length > 0 && <span className="today-options-dot" aria-hidden />}
      </button>
      <Sheet open={open} onClose={() => setOpen(false)} title="Today options">
        <div className="today-options">
          <section className="today-options-group" aria-labelledby="today-options-view">
            <h3 id="today-options-view" className="today-options-label">
              View
            </h3>
            <Segmented
              value={view}
              // Choosing a view is a move to it: the sheet steps aside.
              onChange={(next) => {
                setView(next);
                setOpen(false);
              }}
              onReorder={setTabOrder}
              ariaLabel="Today view"
              layout="fill"
              className="view-switch"
              options={tabOrder.map((tab) => ({ value: tab, label: tab === 'steps' ? 'Steps' : 'Games' }))}
            />
          </section>
          <section className="today-options-group" aria-labelledby="today-options-games">
            <h3 id="today-options-games" className="today-options-label">
              Games
            </h3>
            <GameScopeChip value={scopedGame?.id ?? null} onChange={onScope} now={now} />
          </section>
          <section className="today-options-group" aria-label="Pace and time">
            <ModeOptions state={state} now={now} games={games} fill />
          </section>
          {view === 'steps' && (
            <Disclosure
              open={widgetsOpen}
              onOpenChange={setWidgetsOpen}
              className="today-options-widgets"
              triggerClassName="today-options-label"
              title="Widgets"
              summary={
                <span className="numeral text-muted">
                  {pinned.length}/{ALL_TODAY_WIDGETS.length}
                </span>
              }
            >
              <WidgetOptions heading={false} />
            </Disclosure>
          )}
        </div>
      </Sheet>
    </>
  );
}
