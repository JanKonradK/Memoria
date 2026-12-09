import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { emptyState } from '@memoria/shared';
import { afterEach, expect, it, vi } from 'vitest';
import { makeEvent, makeGame } from '../../shared/test/helpers';
import { EventSheet } from '../src/components/EventSheet';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

afterEach(() => {
  useApp.setState({ state: emptyState() });
  useUI.setState({ undoNotice: null });
  vi.unstubAllGlobals();
});

it('a new event starts with fresh rules after editing a finished banner', () => {
  const game = makeGame();
  const event = makeEvent({
    gameId: game.id,
    name: 'Old banner',
    type: 'banner',
    bannerKind: 'weapon',
    dailyTouch: true,
    notify: false,
    done: true,
    notes: 'Old notes',
  });
  useApp.setState({ state: { ...emptyState(), games: [game], events: [event] } });
  const { rerender } = render(<EventSheet open eventId={event.id} gameId={game.id} />);
  expect(screen.getByLabelText('Name')).toHaveValue('Old banner');
  fireEvent.click(screen.getByRole('button', { name: 'Delete', exact: true }));
  // One click deletes, with Undo; there is no second confirming click.
  expect(useApp.getState().state.events[0]).toMatchObject({ id: event.id, deleted: true });
  expect(useUI.getState().undoNotice?.text).toBe('Deleted Old banner');
  act(() => useUI.getState().undoNotice!.undo());
  expect(useApp.getState().state.events[0]?.deleted).toBeFalsy();
  rerender(<EventSheet open={false} eventId={event.id} gameId={game.id} />);
  rerender(<EventSheet open gameId={game.id} />);
  expect(screen.getByLabelText('Name')).toHaveValue('');
  expect(screen.getByLabelText('Notes')).toHaveValue('');
  expect(screen.getByRole('combobox', { name: 'Type' })).toHaveTextContent('Event');
  expect(screen.getByRole('switch', { name: 'Daily check-in' })).toHaveAttribute('aria-checked', 'false');
  expect(screen.getByRole('switch', { name: 'On Today and in reminders' })).toHaveAttribute('aria-checked', 'true');
  expect(screen.getByRole('radio', { name: 'Not started' })).toBeChecked();
  expect(screen.queryByRole('button', { name: 'Confirm delete' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Keep event' })).not.toBeInTheDocument();
});

it('keeps a draft when its event is deleted and requires an explicit new copy', () => {
  const game = makeGame();
  const event = makeEvent({
    gameId: game.id,
    name: 'Original event',
    start: Date.UTC(2026, 9, 6),
    end: Date.UTC(2026, 9, 10),
  });
  useApp.setState({ state: { ...emptyState(), games: [game], events: [event] } });
  render(<EventSheet open eventId={event.id} gameId={game.id} />);
  fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'My pending change' } });

  act(() => useApp.getState().deleteEvent(event.id));

  expect(screen.getByLabelText('Name')).toHaveValue('My pending change');
  // One primary action, not a dead Save beside the way forward.
  expect(screen.queryByRole('button', { name: 'Save', exact: true })).not.toBeInTheDocument();
  expect(screen.getByRole('alert')).toHaveTextContent('This event was deleted');
  expect(useApp.getState().state.events).toHaveLength(1);
  fireEvent.click(screen.getByRole('button', { name: 'Add as new event', exact: true }));
  expect(useApp.getState().state.events).toEqual([
    expect.objectContaining({ id: event.id, deleted: true }),
    expect.objectContaining({ name: 'My pending change', gameId: game.id }),
  ]);
  expect(useApp.getState().state.events[1]!.id).not.toBe(event.id);
});

it('keeps the event draft timezone when home timezone changes during editing', () => {
  const state = emptyState();
  const game = makeGame();
  useApp.setState({ state: { ...state, games: [game], settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  render(<EventSheet open gameId={game.id} />);
  fireEvent.change(screen.getByLabelText('Name'), { target: { value: 'Fixed time event' } });
  fireEvent.change(screen.getByLabelText('Starts'), { target: { value: '2026-10-07T10:00' } });
  fireEvent.change(screen.getByLabelText('Ends'), { target: { value: '2026-10-07T12:00' } });
  act(() => useApp.getState().updateSettings({ localTz: 'Asia/Tokyo' }));
  fireEvent.change(screen.getByLabelText('Ends'), { target: { value: '2026-10-07T13:00' } });

  expect(screen.getByText('Times in Etc/UTC')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Add event', exact: true }));
  expect(useApp.getState().state.events[0]).toEqual(
    expect.objectContaining({ start: Date.UTC(2026, 9, 7, 10), end: Date.UTC(2026, 9, 7, 13) }),
  );
});

it('carries the end with a moved start, marks the matching length and says what is wrong', () => {
  const state = emptyState();
  const game = makeGame();
  useApp.setState({ state: { ...state, games: [game], settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  render(<EventSheet open gameId={game.id} />);
  fireEvent.change(screen.getByLabelText('Starts'), { target: { value: '2026-10-07T10:00' } });
  fireEvent.change(screen.getByLabelText('Ends'), { target: { value: '2026-10-10T10:00' } });
  const lengths = screen.getByRole('group', { name: 'Set event duration' });
  expect(within(lengths).getByRole('button', { name: 'End 3 days after start' })).toHaveAttribute(
    'aria-pressed',
    'true',
  );
  expect(within(lengths).getByRole('button', { name: 'End 7 days after start' })).toHaveAttribute(
    'aria-pressed',
    'false',
  );

  // A later start keeps the three days.
  fireEvent.change(screen.getByLabelText('Starts'), { target: { value: '2026-10-08T12:00' } });
  expect(screen.getByLabelText('Ends')).toHaveValue('2026-10-11T12:00');

  fireEvent.change(screen.getByLabelText('Ends'), { target: { value: '2026-10-08T09:00' } });
  expect(screen.getByRole('alert')).toHaveTextContent('The end must be after the start.');
  fireEvent.change(screen.getByLabelText('Ends'), { target: { value: '' } });
  expect(screen.getByRole('alert')).toHaveTextContent('Enter a full date and time.');
});

it('starts a new event at its name with a mouse, but not on touch', async () => {
  const game = makeGame();
  useApp.setState({ state: { ...emptyState(), games: [game] } });
  const fine = (matches: boolean) =>
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query === '(pointer: fine)' ? matches : false,
      media: query,
      addEventListener: () => {},
      removeEventListener: () => {},
    }));
  fine(true);
  const { unmount } = render(<EventSheet open gameId={game.id} />);
  await waitFor(() => expect(screen.getByLabelText('Name')).toHaveFocus());
  unmount();

  fine(false);
  render(<EventSheet open gameId={game.id} />);
  await new Promise((resolve) => requestAnimationFrame(resolve));
  expect(screen.getByLabelText('Name')).not.toHaveFocus();
});
