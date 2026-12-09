import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { emptyState, type GameEvent } from '@memoria/shared';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { makeEvent, makeGame } from '../../shared/test/helpers';
import { TimelinePage } from '../src/components/Timeline';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';
import { barCountdown, collapsedSummary, rangeWindow, shortLeft } from '../src/timeline-window';

const NOW = Date.UTC(2026, 10, 18, 12);
const DAY = 86_400_000;
const HOUR = 3_600_000;
const game = makeGame({ id: 'g', name: 'Testland', updatedAt: NOW });
const other = makeGame({ id: 'h', name: 'Otherland', short: 'OL', sort: 1, updatedAt: NOW });

function show(events: GameEvent[]) {
  useApp.setState({ state: { ...emptyState(), games: [game, other], events } });
  return render(
    <TooltipProvider>
      <TimelinePage now={NOW} />
    </TooltipProvider>,
  );
}

afterEach(() => {
  useApp.setState({ state: emptyState() });
  useUI.setState({
    tab: 'today',
    sheet: null,
    timelineView: null,
    timelineShowFinished: false,
    timelineHiddenGameIds: [],
    timelineRange: null,
    scopedGameId: null,
    backlogFocusRef: null,
    backlogPreset: 'all',
    drawerOpen: false,
    drawerGameId: null,
  });
});

const rowOf = (container: HTMLElement, id: string) =>
  container.querySelector(`[data-event-id="${id}"]`)?.closest('.tl-row');

describe('the packed timeline', () => {
  it('puts events that do not overlap on one row, and banners on their own', () => {
    const { container } = show([
      makeEvent({ id: 'first', gameId: game.id, name: 'First', start: NOW - 3 * DAY, end: NOW + DAY }),
      makeEvent({ id: 'next', gameId: game.id, name: 'Next', start: NOW + 2 * DAY, end: NOW + 9 * DAY }),
      makeEvent({ id: 'over', gameId: game.id, name: 'Overlaps', start: NOW, end: NOW + 4 * DAY }),
      makeEvent({ id: 'banner', gameId: game.id, name: 'Banner', type: 'banner', start: NOW - DAY, end: NOW + DAY }),
    ]);
    expect(rowOf(container, 'first')).toBe(rowOf(container, 'next'));
    expect(rowOf(container, 'over')).not.toBe(rowOf(container, 'first'));
    expect(container.querySelector('[data-timeline-event-group="banners"] [data-event-id="banner"]')).not.toBeNull();
    expect(screen.getByText('Banners')).toBeInTheDocument();
  });

  it('ticks an event done from its bar, and it stays faded on its row', () => {
    const { container } = show([
      makeEvent({ id: 'e', gameId: game.id, name: 'Daily login', start: NOW - DAY, end: NOW + DAY }),
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Mark Daily login done' }));
    expect(useApp.getState().state.events[0]!.done).toBe(true);
    expect(container.querySelector('[data-event-id="e"]')).toHaveAttribute('data-done', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Restore Daily login' }));
    expect(useApp.getState().state.events[0]!.done).toBe(false);
  });

  it('opens an event bar on its branch in the Backlog, scoped to its game', () => {
    show([
      makeEvent({ id: 'e', gameId: game.id, name: 'Story', type: 'event', start: NOW - DAY, end: NOW + DAY }),
      makeEvent({
        id: 'k',
        gameId: game.id,
        name: 'Keyed',
        type: 'event',
        sourceKey: 'tl:keyed',
        start: NOW - DAY,
        end: NOW + DAY,
      }),
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Open Testland event: Story' }));
    expect(useUI.getState()).toMatchObject({
      tab: 'backlog',
      backlogPreset: 'all',
      scopedGameId: game.id,
      backlogFocusRef: 'ev:id:e',
      sheet: null,
    });
    fireEvent.click(screen.getByRole('button', { name: 'Open Testland event: Keyed' }));
    expect(useUI.getState().backlogFocusRef).toBe('ev:tl:keyed');
  });

  it('opens a banner bar on the game drawer’s Pulls in one tap, and maintenance in the quick view', () => {
    show([
      makeEvent({ id: 'b', gameId: other.id, name: 'Limited', type: 'banner', start: NOW - DAY, end: NOW + DAY }),
      makeEvent({
        id: 'm',
        gameId: game.id,
        name: 'Downtime',
        type: 'maintenance',
        start: NOW + HOUR,
        end: NOW + 3 * HOUR,
      }),
    ]);
    fireEvent.click(screen.getByRole('button', { name: 'Open Otherland event: Limited' }));
    expect(useUI.getState()).toMatchObject({ drawerOpen: true, drawerGameId: other.id, drawerSection: 'pulls' });
    expect(useUI.getState().tab).not.toBe('backlog');
    fireEvent.click(screen.getByRole('button', { name: 'Open Testland event: Downtime' }));
    expect(useUI.getState().sheet).toEqual({ kind: 'eventPeek', eventId: 'm' });
  });

  it('offers two views, Timeline and Month, and opens on the Timeline', () => {
    const { container } = show([
      makeEvent({ id: 'e', gameId: game.id, name: 'Story', start: NOW - DAY, end: NOW + DAY }),
    ]);
    const views = within(screen.getByRole('radiogroup', { name: 'Event view' }));
    expect(views.getAllByRole('radio').map((item) => item.getAttribute('aria-label'))).toEqual(['Timeline', 'Month']);
    expect(views.getByRole('radio', { name: 'Timeline' })).toHaveAttribute('aria-checked', 'true');
    expect(container.querySelector('.timeline-board')).not.toBeNull();
    fireEvent.click(views.getByRole('radio', { name: 'Month' }));
    expect(useUI.getState().timelineView).toBe('month');
    expect(container.querySelector('.timeline-board')).toBeNull();
  });

  it('sends an old Agenda or Soon view to its Backlog preset', () => {
    useUI.getState().setTimelineView('agenda');
    expect(useUI.getState()).toMatchObject({ tab: 'backlog', backlogPreset: 'deadline', timelineView: null });
    useUI.getState().setTimelineView('soon');
    expect(useUI.getState()).toMatchObject({ tab: 'backlog', backlogPreset: 'ending-soon', timelineView: null });
  });

  it('shows one game in scope with its strip, leaving the hidden lanes as they were', () => {
    useUI.setState({ scopedGameId: other.id, timelineHiddenGameIds: [other.id] });
    show([
      makeEvent({ id: 'e', gameId: game.id, name: 'Here', start: NOW - DAY, end: NOW + DAY }),
      makeEvent({ id: 'o', gameId: other.id, name: 'There', start: NOW - DAY, end: NOW + DAY }),
    ]);
    expect(screen.getByRole('button', { name: /^Games shown: Otherland/ })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Otherland at a glance' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Open Otherland event: There' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open Testland event: Here' })).toBeNull();
    expect(useUI.getState().timelineHiddenGameIds).toEqual([other.id]);
    fireEvent.click(screen.getByRole('button', { name: 'Drawer' }));
    expect(useUI.getState()).toMatchObject({ drawerOpen: true, drawerGameId: other.id, drawerSection: 'resources' });
  });

  it('collapses a game to one summary line', () => {
    show([
      makeEvent({ id: 'a', gameId: game.id, name: 'VOLT TRIP', start: NOW - DAY, end: NOW + 5 * HOUR }),
      makeEvent({ id: 'b', gameId: game.id, name: 'Other', start: NOW - DAY, end: NOW + 6 * HOUR }),
    ]);
    fireEvent.click(screen.getByRole('button', { name: /^Testland 2 events/, expanded: true }));
    expect(screen.getByText('VOLT TRIP and 1 more end today')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Open Testland event: Other' })).not.toBeInTheDocument();
  });

  it('hides a game from its logo in the filter and shows it again', () => {
    show([makeEvent({ id: 'e', gameId: other.id, name: 'Elsewhere', start: NOW - DAY, end: NOW + DAY })]);
    const toggle = within(screen.getByRole('group', { name: 'Games shown' })).getByRole('button', {
      name: /^Otherland/,
    });
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByRole('button', { name: 'Open Otherland event: Elsewhere' })).not.toBeInTheDocument();
    fireEvent.click(toggle);
    expect(screen.getByRole('button', { name: 'Open Otherland event: Elsewhere' })).toBeInTheDocument();
  });

  it('changes range and steps through weeks, with Today bringing now back', () => {
    const { container } = show([]);
    const days = () => container.querySelectorAll('[data-timeline-tick]').length;
    expect(days()).toBe(28);
    fireEvent.click(screen.getByRole('radio', { name: 'Week' }));
    expect(days()).toBe(7);
    expect(container.querySelector('[data-timeline-now]')).not.toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Later week' }));
    expect(container.querySelector('[data-timeline-now]')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Show today' }));
    expect(container.querySelector('[data-timeline-now]')).not.toBeNull();
  });

  it('steps one week per trackpad swipe, however long its momentum runs', () => {
    vi.useFakeTimers();
    try {
      const { container } = show([]);
      fireEvent.click(screen.getByRole('radio', { name: 'Week' }));
      const board = container.querySelector('.tl-board')!;
      expect(container.querySelector('[data-timeline-now]')).not.toBeNull();
      // One swipe and its momentum tail: the first 140px step, then a stream with no rest.
      fireEvent.wheel(board, { deltaX: 160, deltaY: 0 });
      expect(container.querySelector('[data-timeline-now]')).toBeNull();
      for (let i = 0; i < 6; i++) {
        act(() => vi.advanceTimersByTime(100));
        fireEvent.wheel(board, { deltaX: 160, deltaY: 0 });
      }
      // The wheel rests, then a fresh swipe back steps once to this week again.
      act(() => vi.advanceTimersByTime(200));
      fireEvent.wheel(board, { deltaX: -160, deltaY: 0 });
      expect(container.querySelector('[data-timeline-now]')).not.toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('steps weeks with [ and ], and T brings today back, never while typing', () => {
    const { container } = show([]);
    fireEvent.click(screen.getByRole('radio', { name: 'Week' }));
    const now = () => container.querySelector('[data-timeline-now]');
    fireEvent.keyDown(window, { key: ']' });
    expect(now()).toBeNull();
    fireEvent.keyDown(window, { key: 't' });
    expect(now()).not.toBeNull();
    fireEvent.keyDown(window, { key: '[' });
    expect(now()).toBeNull();
    fireEvent.keyDown(window, { key: 'T' });
    expect(now()).not.toBeNull();
    // A modifier, a field or an open sheet keeps the keys for themselves.
    fireEvent.keyDown(window, { key: ']', ctrlKey: true });
    expect(now()).not.toBeNull();
    const field = document.createElement('input');
    document.body.append(field);
    fireEvent.keyDown(field, { key: ']' });
    expect(now()).not.toBeNull();
    field.remove();
    act(() => useUI.setState({ sheet: { kind: 'event' } }));
    fireEvent.keyDown(window, { key: ']' });
    expect(now()).not.toBeNull();
  });

  it('draws maintenance as a band and a livestream as a milestone, both openable', () => {
    const { container } = show([
      makeEvent({
        id: 'm',
        gameId: game.id,
        name: 'v3.4 maintenance',
        type: 'maintenance',
        start: NOW + DAY,
        end: NOW + DAY + 5 * HOUR,
      }),
      makeEvent({
        id: 's',
        gameId: game.id,
        name: '3.4 Special Program',
        type: 'livestream',
        start: NOW + 2 * DAY,
        end: NOW + 2 * DAY + HOUR,
      }),
      makeEvent({
        id: 'p',
        gameId: game.id,
        name: '3.5 Special Program — predicted window',
        type: 'livestream',
        start: NOW + 9 * DAY,
        end: NOW + 12 * DAY,
      }),
    ]);
    expect(container.querySelector('.tl-maint[data-event-id="m"]')).not.toBeNull();
    expect(container.querySelector('.tl-milestone[data-event-id="s"]')).not.toBeNull();
    expect(container.querySelector('.tl-bar[data-event-id="p"]')).toHaveAttribute('data-predicted', 'true');
    expect(screen.getByRole('button', { name: 'Open Testland event: v3.4 maintenance' })).toBeInTheDocument();
  });
});

describe('timeline wording', () => {
  const tz = 'UTC';
  it('counts down inside the bar in urgency tones', () => {
    expect(barCountdown({ start: NOW - DAY, end: NOW + 5 * HOUR }, NOW, NOW + 20 * DAY, tz)).toEqual({
      label: '5h',
      tone: 'rose',
    });
    expect(barCountdown({ start: NOW - DAY, end: NOW + 2 * DAY + 4 * HOUR }, NOW, NOW + 20 * DAY, tz)).toEqual({
      label: '2d 4h',
      tone: 'warn',
    });
    expect(barCountdown({ start: NOW + 2 * DAY, end: NOW + 9 * DAY }, NOW, NOW + 20 * DAY, tz).label).toBe('in 2d 0h');
    expect(barCountdown({ start: NOW - DAY, end: NOW + 40 * DAY }, NOW, NOW + 20 * DAY, tz).label).toBe('to 28 Dec');
    expect(barCountdown({ start: NOW - DAY, end: NOW + DAY, done: true }, NOW, NOW + 20 * DAY, tz)).toEqual({
      label: 'done',
      tone: 'ok',
    });
    expect(shortLeft(12 * DAY + 5 * HOUR)).toBe('12d');
  });

  it('summarises a collapsed game by what ends first', () => {
    const e = (name: string, end: number) => ({ name, type: 'event', start: NOW - DAY, end });
    expect(collapsedSummary([e('A', NOW + HOUR), e('B', NOW + 2 * HOUR), e('C', NOW + 3 * DAY)], NOW, tz)).toBe(
      'A and 1 more end today',
    );
    expect(collapsedSummary([e('A', NOW + DAY)], NOW, tz, true)).toBe('A ends tomorrow at 12:00');
    expect(collapsedSummary([], NOW, tz)).toBe('Nothing running');
  });

  it('opens a week on yesterday and four weeks a week back', () => {
    const week = rangeWindow(NOW, tz, 'week');
    expect(week.start).toBe(Date.UTC(2026, 10, 17));
    expect(week.end - week.start).toBe(7 * DAY);
    const month = rangeWindow(NOW, tz, 'month', 1);
    expect(month.start).toBe(Date.UTC(2026, 10, 18));
    expect(month.end - month.start).toBe(28 * DAY);
  });
});
