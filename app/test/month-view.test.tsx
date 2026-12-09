import { fireEvent, render, screen } from '@testing-library/react';
import type { Game, GameEvent } from '@memoria/shared';
import { describe, expect, it, vi } from 'vitest';
import { MonthView } from '../src/components/calendar/MonthView';

// Wednesday 18 November 2026, 14:00 in Warsaw.
const NOW = Date.UTC(2026, 10, 18, 13);
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const TZ = 'Europe/Warsaw';
const game: Game = {
  id: 'nikke',
  name: 'NIKKE',
  short: 'NIKKE',
  color: '#ff6b70',
  icon: '',
  platform: 'both',
  tz: 'UTC',
  dailyResetHour: 4,
  weeklyResetDay: 1,
  monthlyResetDay: 1,
  paused: false,
  sort: 0,
  updatedAt: NOW,
};
function event(id: string, overrides: Partial<GameEvent> = {}): GameEvent {
  return {
    id,
    gameId: game.id,
    name: id,
    type: 'event',
    start: NOW - DAY,
    end: NOW + HOUR,
    dailyTouch: false,
    notify: true,
    notes: '',
    updatedAt: NOW,
    ...overrides,
  };
}
function props(events: GameEvent[]) {
  return {
    games: [game],
    events,
    now: NOW,
    localTz: TZ,
    morning: 9 * 60,
    showFinished: false,
    onOpenEvent: vi.fn(),
    onToggleEvent: vi.fn(),
  };
}

describe('month', () => {
  it('draws the month in Monday-first weeks with what ends, today and a panel for the chosen day', async () => {
    const options = props([
      event('VOLT TRIP', { end: NOW + 6 * HOUR }),
      event('FLIGHT D-DAY', { start: NOW + DAY, end: NOW + 8 * DAY }),
      event('Update', { type: 'maintenance', start: NOW + DAY - HOUR, end: NOW + DAY + HOUR }),
    ]);
    render(<MonthView {...options} />);
    expect(await screen.findByRole('heading', { name: 'November 2026' }, { timeout: 5000 })).toBeInTheDocument();
    const today = screen.getByRole('button', { name: /^Wednesday 18 November, today/ });
    expect(today).toHaveAttribute('aria-pressed', 'true');
    expect(today).toHaveAttribute('aria-current', 'date');
    expect(screen.getByRole('heading', { name: 'Today · Wednesday 18 November' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /^Ends 1/ })).toBeInTheDocument();
    expect(screen.getByText('VOLT TRIP', { selector: '.cal-end' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^Thursday 19 November, 1 starts, maintenance/ })).toBeInTheDocument();

    // Arrow keys move the chosen day; Page Down turns the month.
    fireEvent.keyDown(today, { key: 'ArrowRight' });
    expect(screen.getByRole('heading', { name: 'Thursday 19 November' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /^Starts 1/ })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: /^Also 1/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /^FLIGHT D-DAY/ }));
    expect(options.onOpenEvent).toHaveBeenCalledWith(expect.objectContaining({ name: 'FLIGHT D-DAY' }));
    // A day with nothing ending still offers what is running.
    fireEvent.keyDown(screen.getByRole('button', { name: /^Thursday 19 November/ }), { key: 'ArrowRight' });
    expect(screen.getByRole('heading', { name: /^Still running 1/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Next month' }));
    expect(screen.getByRole('heading', { name: 'December 2026' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Tuesday 1 December' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Today' }));
    expect(screen.getByRole('heading', { name: 'November 2026' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Today · Wednesday 18 November' })).toBeInTheDocument();
  });
});
