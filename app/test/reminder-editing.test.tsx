import { useState } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { emptyState } from '@memoria/shared';
import { afterEach, expect, it } from 'vitest';
import { makeGame } from '../../shared/test/helpers';
import { ConfirmHost } from '../src/components/ConfirmDialog';
import { createReminderDraft, GameReminders } from '../src/components/settings/GameReminders';
import { ReminderSheet } from '../src/components/ReminderSheet';
import { useApp } from '../src/store';

const game = makeGame();
function Editor() {
  const [draft, setDraft] = useState(() => createReminderDraft('Etc/UTC'));
  return <GameReminders game={game} draft={draft} setDraft={setDraft} />;
}

afterEach(() => useApp.setState({ state: emptyState() }));

it('keeps an edited reminder if it is deleted elsewhere and can save a new copy', () => {
  useApp.setState({ state: { ...emptyState(), games: [game] } });
  useApp.getState().addReminder('Claim rewards', Date.now() + 3_600_000, game.id);
  const id = useApp.getState().state.reminders[0]!.id;
  render(<Editor />);
  fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Claim rewards' }));
  fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Claim all rewards' } });

  act(() => useApp.getState().deleteReminder(id));

  expect(screen.getByLabelText('Reminder message')).toHaveValue('Claim all rewards');
  // One primary action, not a dead Save beside the way forward.
  expect(screen.queryByRole('button', { name: 'Save reminder', exact: true })).not.toBeInTheDocument();
  expect(screen.getByRole('alert')).toHaveTextContent('This reminder was deleted');
  fireEvent.click(screen.getByRole('button', { name: 'Add as new reminder', exact: true }));
  expect(useApp.getState().state.reminders).toEqual([
    expect.objectContaining({ id, deleted: true }),
    expect.objectContaining({ message: 'Claim all rewards', gameId: game.id }),
  ]);
  expect(useApp.getState().state.reminders[1]!.id).not.toBe(id);
  expect(screen.getByLabelText('Reminder message')).toHaveValue('');
});

it('moves focus to the selected reminder and explains an invalid date', () => {
  useApp.setState({ state: { ...emptyState(), games: [game] } });
  useApp.getState().addReminder('Claim rewards', Date.now() + 3_600_000, game.id);
  render(<Editor />);
  fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Claim rewards' }));
  expect(screen.getByLabelText('Reminder message')).toHaveFocus();
  fireEvent.change(screen.getByLabelText('When'), { target: { value: '' } });
  expect(screen.getByLabelText('When')).toHaveAttribute('aria-invalid', 'true');
  expect(screen.getByLabelText('When')).toHaveAccessibleDescription('Enter a valid date and time.');
  expect(screen.getByRole('button', { name: 'Save reminder', exact: true })).toBeDisabled();
});

it('distinguishes reminder accounts and saves the chosen account', () => {
  useApp.setState({
    state: {
      ...emptyState(),
      games: [
        makeGame({ id: 'main', name: 'Same game', accountLabel: 'Main EU' }),
        makeGame({ id: 'alt', name: 'Same game', accountLabel: 'Alt NA', paused: true }),
      ],
    },
  });
  render(<ReminderSheet open />);
  fireEvent.keyDown(screen.getByRole('combobox', { name: 'Game (optional)' }), { key: 'Enter' });
  expect(screen.getByRole('option', { name: 'Same game · Main EU' })).toBeInTheDocument();
  expect(screen.getByRole('option', { name: 'Same game · Alt NA · Paused' })).toBeInTheDocument();
  fireEvent.click(screen.getByRole('option', { name: 'Same game · Alt NA · Paused' }));
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'Account reminder' } });
  fireEvent.click(screen.getByRole('button', { name: 'Add reminder', exact: true }));
  expect(useApp.getState().state.reminders[0]?.gameId).toBe('alt');
});

it('can change a selected account back to No game inside the reminder form', () => {
  useApp.setState({ state: { ...emptyState(), games: [game] } });
  render(<ReminderSheet open />);
  const select = screen.getByRole('combobox', { name: 'Game (optional)' });
  fireEvent.keyDown(select, { key: 'Enter' });
  fireEvent.click(screen.getByRole('option', { name: game.name }));
  expect(select).toHaveTextContent(game.name);
  fireEvent.keyDown(select, { key: 'Enter' });
  fireEvent.click(screen.getByRole('option', { name: 'No game' }));
  expect(select).toHaveTextContent('No game');
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'Unassigned reminder' } });
  fireEvent.click(screen.getByRole('button', { name: 'Add reminder', exact: true }));
  expect(useApp.getState().state.reminders[0]).toEqual(
    expect.objectContaining({ message: 'Unassigned reminder', gameId: null }),
  );
});

it('keeps a new reminder time fixed when home timezone changes and uses the new zone next time', () => {
  const state = emptyState();
  useApp.setState({ state: { ...state, settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  const { rerender } = render(<ReminderSheet open />);
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'Fixed reminder time' } });
  // Well ahead of the clock, so the time is still to come whenever this runs.
  const year = new Date().getUTCFullYear() + 1;
  fireEvent.change(screen.getByLabelText('When'), { target: { value: `${year}-10-07T10:00` } });
  act(() => useApp.getState().updateSettings({ localTz: 'Asia/Tokyo' }));
  expect(screen.getByText('Times in Etc/UTC')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Add reminder', exact: true }));
  expect(useApp.getState().state.reminders[0]?.at).toBe(Date.UTC(year, 9, 7, 10));

  rerender(<ReminderSheet open={false} />);
  rerender(<ReminderSheet open />);
  expect(screen.getByText('Times in Asia/Tokyo')).toBeInTheDocument();
});

it('does not move an existing reminder when a timezone sync arrives during editing', () => {
  const state = emptyState();
  const at = Date.UTC(2026, 9, 7, 10);
  useApp.setState({ state: { ...state, games: [game], settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  useApp.getState().addReminder('Keep this time', at, game.id);
  render(<Editor />);
  fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Keep this time' }));
  act(() => useApp.getState().updateSettings({ localTz: 'Asia/Tokyo' }));
  fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Same time, new message' } });
  fireEvent.click(screen.getByRole('button', { name: 'Save reminder', exact: true }));
  expect(useApp.getState().state.reminders[0]).toEqual(
    expect.objectContaining({ message: 'Same time, new message', at }),
  );
});

it('asks in the app before Cancel throws away an edited reminder', async () => {
  useApp.setState({ state: { ...emptyState(), games: [game] } });
  useApp.getState().addReminder('Claim rewards', Date.now() + 3_600_000, game.id);
  render(
    <>
      <Editor />
      <ConfirmHost />
    </>,
  );
  fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Claim rewards' }));
  fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Claim all rewards' } });

  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  let question = await screen.findByRole('alertdialog', { name: 'Discard your unsaved changes?' });
  fireEvent.click(within(question).getByRole('button', { name: 'Keep editing' }));
  await waitFor(() => expect(screen.queryByRole('alertdialog')).toBeNull());
  expect(screen.getByLabelText('Reminder message')).toHaveValue('Claim all rewards');

  fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
  question = await screen.findByRole('alertdialog', { name: 'Discard your unsaved changes?' });
  fireEvent.click(within(question).getByRole('button', { name: 'Discard' }));
  await waitFor(() => expect(screen.getByLabelText('Reminder message')).toHaveValue(''));
  expect(useApp.getState().state.reminders[0]?.message).toBe('Claim rewards');
});

it('refuses a one-off time that has passed, but starts a repeating one at its next turn', () => {
  const state = emptyState();
  useApp.setState({ state: { ...state, settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  render(<ReminderSheet open />);
  fireEvent.change(screen.getByLabelText('Message'), { target: { value: 'Daily login' } });
  const past = Date.now() - 2 * 86_400_000 - 3_600_000;
  const pastText = new Date(past).toISOString().slice(0, 16);
  fireEvent.change(screen.getByLabelText('When'), { target: { value: pastText } });
  expect(screen.getByLabelText('When')).toHaveAccessibleDescription('That time has passed.');
  expect(screen.getByRole('button', { name: 'Add reminder', exact: true })).toBeDisabled();

  fireEvent.keyDown(screen.getByRole('combobox', { name: 'Repeat' }), { key: 'Enter' });
  fireEvent.click(screen.getByRole('option', { name: 'Every day' }));
  expect(screen.queryByText('That time has passed.')).toBeNull();
  fireEvent.click(screen.getByRole('button', { name: 'Add reminder', exact: true }));
  const saved = useApp.getState().state.reminders[0]!;
  expect(saved.repeatDays).toBe(1);
  // Rolled forward in whole days: still on the same minute of the day, and in the next 24 hours.
  expect(saved.at).toBeGreaterThan(Date.now());
  expect(saved.at - Date.now()).toBeLessThanOrEqual(86_400_000);
  expect((saved.at - Date.parse(`${pastText}Z`)) % 86_400_000).toBe(0);
});

it('sets the time from the quick choices, in the sheet zone', () => {
  const state = emptyState();
  useApp.setState({ state: { ...state, settings: { ...state.settings, localTz: 'Etc/UTC' } } });
  render(<ReminderSheet open />);
  const quick = screen.getByRole('group', { name: 'Quick times' });
  fireEvent.click(within(quick).getByRole('button', { name: 'Tomorrow at 09:00' }));
  const tomorrow = new Date(Date.now() + 86_400_000).toISOString().slice(0, 10);
  expect(screen.getByLabelText('When')).toHaveValue(`${tomorrow}T09:00`);
  fireEvent.click(within(quick).getByRole('button', { name: 'In three hours' }));
  const when = Date.parse(`${(screen.getByLabelText('When') as HTMLInputElement).value}Z`);
  expect(Math.abs(when - (Date.now() + 3 * 3_600_000))).toBeLessThan(60_000);
});
