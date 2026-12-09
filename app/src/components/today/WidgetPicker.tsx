import { ALL_TODAY_WIDGETS, useUI, type TodayWidgetId } from '../../ui-store';
import { useMediaQuery } from '../../hooks';
import { moveItem } from '../../util';
import { Popover } from '../primitives';
import { Btn, Toggle, Tooltip } from '../ui';

export const WIDGET_CATALOG: Readonly<Record<TodayWidgetId, { title: string; blurb: string }>> = {
  pulse: { title: 'Daily Pulse', blurb: 'Completion ring and per-game daily progress bars' },
  energy: { title: 'Energy Radar', blurb: 'Live energy meters and cap countdowns across all games' },
  checkpoints: { title: 'Next Checkpoints', blurb: 'Upcoming reset, cap, and event deadline windows' },
  active: { title: 'Drops & Banners', blurb: 'Active 2× drop bonuses and featured limited banners' },
  codes: { title: 'Redeem Codes', blurb: 'Live gift codes with one-click copy and claim links' },
  story: { title: 'Story Queue', blurb: 'Next unlocked main story steps with quick tick-off' },
  upcoming: { title: 'Coming Up', blurb: 'Side column for This week, Livestreams, and Starting soon' },
};

/**
 * Today pinboard customizer: lets the user toggle any widget on or off,
 * reorder pinned widgets with touch/keyboard buttons, choose mobile rail
 * placement, and reset the board layout in one click. The desktop popover and
 * the phone's Today options sheet both hold it; the sheet names it itself.
 */
export function WidgetOptions({ heading = true }: { heading?: boolean }) {
  const pinned = useUI((ui) => ui.todayWidgets);
  const setWidgets = useUI((ui) => ui.setTodayWidgets);
  const toggle = useUI((ui) => ui.toggleTodayWidget);
  const reset = useUI((ui) => ui.resetTodayWidgets);
  const placement = useUI((ui) => ui.todayPinboardPlacement);
  const setPlacement = useUI((ui) => ui.setTodayPinboardPlacement);
  const phone = useMediaQuery('(max-width: 767px)');

  const orderedIds: TodayWidgetId[] = [...pinned, ...ALL_TODAY_WIDGETS.filter((id) => !pinned.includes(id))];
  const movePinned = (id: TodayWidgetId, delta: -1 | 1) => {
    const index = pinned.indexOf(id);
    const target = pinned[index + delta];
    if (index < 0 || !target) return;
    const next = moveItem(pinned, id, target);
    if (next) setWidgets(next);
  };
  const resetButton = (
    <Btn kind="ghost" onClick={reset}>
      Reset
    </Btn>
  );

  return (
    <div className="today-widgets-body">
      {heading && (
        <div className="today-widgets-head">
          <span className="text-meta font-semibold text-fg">Pinboard widgets</span>
          {resetButton}
        </div>
      )}
      {phone && (
        <div className="today-widgets-item">
          <div className="min-w-0 flex-1">
            <div className="text-meta font-semibold text-fg">Pinboard below steps</div>
            <div className="text-label text-muted">Start directly on your Steps list on phones</div>
          </div>
          <Toggle
            checked={placement === 'below'}
            onChange={(below) => setPlacement(below ? 'below' : 'above')}
            ariaLabel="Pinboard below steps"
          />
        </div>
      )}
      <ul className="today-widgets-list">
        {orderedIds.map((id) => {
          const meta = WIDGET_CATALOG[id];
          const pinIndex = pinned.indexOf(id);
          const on = pinIndex >= 0;
          return (
            <li key={id} className="today-widgets-item">
              <div className="min-w-0 flex-1">
                <div className="text-meta font-semibold text-fg">{meta.title}</div>
                <div className="text-label text-muted">{meta.blurb}</div>
              </div>
              {on && (
                <span className="today-widgets-order">
                  <button
                    type="button"
                    className="today-widgets-move"
                    aria-label={`Move ${meta.title} up`}
                    disabled={pinIndex === 0}
                    onClick={() => movePinned(id, -1)}
                  >
                    ↑
                  </button>
                  <button
                    type="button"
                    className="today-widgets-move"
                    aria-label={`Move ${meta.title} down`}
                    disabled={pinIndex === pinned.length - 1}
                    onClick={() => movePinned(id, 1)}
                  >
                    ↓
                  </button>
                </span>
              )}
              <Toggle checked={on} onChange={() => toggle(id)} ariaLabel={meta.title} />
            </li>
          );
        })}
      </ul>
      <p className="text-label text-muted">
        {phone
          ? 'Use the arrows to reorder widgets, or tap any widget header on Today to expand it.'
          : 'Drag any pinned widget on Today or use the arrows above to rearrange.'}
      </p>
      {!heading && <div className="today-widgets-foot">{resetButton}</div>}
    </div>
  );
}

/** The widgets control on a wide window: a quiet pill, the pinboard behind it. */
export function WidgetPicker() {
  const pinned = useUI((ui) => ui.todayWidgets);
  return (
    <Popover
      label="Today widgets"
      align="end"
      className="today-widgets-panel"
      trigger={(props) => (
        <Tooltip content={`${pinned.length} of ${ALL_TODAY_WIDGETS.length} shown`}>
          <button type="button" className="today-mode today-widgets-btn" aria-label="Widgets" {...props}>
            <svg
              viewBox="0 0 16 16"
              aria-hidden
              className="h-3.5 w-3.5 shrink-0"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.5"
            >
              <rect x="2" y="2" width="5" height="5" rx="1.2" />
              <rect x="9" y="2" width="5" height="5" rx="1.2" />
              <rect x="2" y="9" width="5" height="5" rx="1.2" />
              <rect x="9" y="9" width="5" height="5" rx="1.2" />
            </svg>
            <span>Widgets</span>
          </button>
        </Tooltip>
      )}
    >
      <WidgetOptions />
    </Popover>
  );
}
