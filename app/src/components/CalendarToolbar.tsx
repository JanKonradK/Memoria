import { useUI, type TimelineView } from '../ui-store';
import { Segmented } from './ui';

/**
 * Two ways to look at what is coming: time bars and a month grid. The old
 * Agenda and Ending soon are the Backlog's By deadline and Ending soon.
 */
const VIEWS: { value: TimelineView; label: string }[] = [
  { value: 'lanes', label: 'Timeline' },
  { value: 'month', label: 'Month' },
];

/** The Calendar's view switch: one quiet pill row, the chosen view raised. */
export function CalendarToolbar({ view, fill = false }: { view: TimelineView; fill?: boolean }) {
  const setTab = useUI((s) => s.setTab);
  const setView = useUI((s) => s.setTimelineView);
  return (
    <Segmented
      value={view}
      onChange={(next) => {
        setView(next);
        setTab('timeline');
      }}
      ariaLabel="Event view"
      layout={fill ? 'fill' : 'fit'}
      className="calendar-view-switch"
      options={VIEWS}
    />
  );
}
