import { ALL_TODAY_WIDGETS, useUI, type TodayWidgetId } from '../../ui-store';
import { Popover } from '../primitives';
import { Btn, Toggle } from '../ui';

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
 * Today pinboard customizer: lets the user toggle any widget on or off and
 * reset the board layout in one click.
 */
export function WidgetPicker() {
  const pinned = useUI((ui) => ui.todayWidgets);
  const toggle = useUI((ui) => ui.toggleTodayWidget);
  const reset = useUI((ui) => ui.resetTodayWidgets);

  return (
    <Popover
      label="Today widgets"
      align="end"
      className="today-widgets-panel"
      trigger={(props) => (
        <button type="button" className="today-mode today-widgets-btn" {...props}>
          <svg
            viewBox="0 0 16 16"
            aria-hidden
            className="h-3.5 w-3.5"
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
          <span className="today-widgets-count numeral">
            {pinned.length}/{ALL_TODAY_WIDGETS.length}
          </span>
        </button>
      )}
    >
      <div className="today-widgets-body">
        <div className="today-widgets-head">
          <span className="text-meta font-semibold text-fg">Pinboard widgets</span>
          <Btn kind="ghost" onClick={reset}>
            Reset
          </Btn>
        </div>
        <ul className="today-widgets-list">
          {ALL_TODAY_WIDGETS.map((id) => {
            const meta = WIDGET_CATALOG[id];
            const on = pinned.includes(id);
            return (
              <li key={id} className="today-widgets-item">
                <div className="min-w-0 flex-1">
                  <div className="text-meta font-semibold text-fg">{meta.title}</div>
                  <div className="text-label text-muted">{meta.blurb}</div>
                </div>
                <Toggle checked={on} onChange={() => toggle(id)} ariaLabel={meta.title} />
              </li>
            );
          })}
        </ul>
        <p className="text-label text-muted">Drag any pinned widget on Today to rearrange.</p>
      </div>
    </Popover>
  );
}
