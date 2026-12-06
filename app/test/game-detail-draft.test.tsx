import { act, fireEvent, render, renderHook, screen, waitFor, within } from '@testing-library/react';
import { emptyState, SERVER_TZ_OPTIONS, type Game } from '@memoria/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useGameDraft } from '../src/components/game-detail/useGameDraft';
import { ConfirmHost } from '../src/components/ConfirmDialog';
import { GameDetailSheet } from '../src/components/GameDetail';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

const game: Game = {
  id: 'draft-game',
  name: 'Original name',
  accountLabel: 'Original account',
  short: 'OG',
  color: '#8b5cf6',
  icon: '',
  platform: 'both',
  tz: 'Etc/UTC',
  dailyResetHour: 4,
  weeklyResetDay: 1,
  monthlyResetDay: 1,
  paused: false,
  sort: 0,
  notes: 'Original notes',
  updatedAt: 1,
};

const originalUpdateGame = useApp.getState().updateGame;
const serverTz = (utcOffset: number) =>
  SERVER_TZ_OPTIONS.find((option) => {
    const match = /^Etc\/GMT([+-])(\d+)$/.exec(option.tz);
    if (!match) return false;
    const hours = Number(match[2]);
    return (match[1] === '-' ? hours : -hours) === utcOffset;
  })?.tz;

function renderDetail(currentGame: Game = game) {
  const updateGame = vi.fn(originalUpdateGame);
  useApp.setState({
    state: { ...emptyState(), games: [currentGame] },
    updateGame,
  });
  useUI.setState({ sheet: { kind: 'game', gameId: currentGame.id } });
  render(
    <>
      <GameDetailSheet gameId={currentGame.id} open />
      <ConfirmHost />
    </>,
  );
  return updateGame;
}

/** The discard question, answered: Keep editing or Discard. */
async function answerDiscard(answer: 'Keep editing' | 'Discard') {
  const question = await screen.findByRole('alertdialog', { name: 'Discard your unsaved changes?' });
  fireEvent.click(within(question).getByRole('button', { name: answer }));
  await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
}

const noQuestion = () => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();

beforeEach(() => {
  vi.stubGlobal(
    'matchMedia',
    vi.fn().mockReturnValue({
      matches: true,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    }),
  );
});

afterEach(() => {
  vi.useRealTimers();
  useApp.setState({ state: emptyState(), updateGame: originalUpdateGame });
  useUI.setState({ sheet: null });
});

describe('GameDetail drafts and server', () => {
  it.each([
    ['Tasks', 'New task name'],
    ['Quick spend', 'Label, e.g. Domain'],
    ['Reminders', 'Reminder message'],
  ])('keeps an unsaved %s draft when Done is rejected', async (tab, label) => {
    renderDetail();
    // Quick spends are a section of the Resets & resources tab.
    fireEvent.click(screen.getByRole('tab', { name: tab === 'Quick spend' ? 'Resets & resources' : tab }));
    const input = tab === 'Quick spend' ? screen.getByPlaceholderText(label) : screen.getByLabelText(label);
    fireEvent.change(input, { target: { value: 'Keep this draft' } });

    fireEvent.click(screen.getByRole('button', { name: 'Done', exact: true }));
    await answerDiscard('Keep editing');

    expect(useUI.getState().sheet).toEqual({ kind: 'game', gameId: game.id });
    expect(input).toHaveValue('Keep this draft');
  });

  it('closes once a discard is confirmed', async () => {
    renderDetail();
    fireEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Throw this away' } });
    fireEvent.click(screen.getByRole('button', { name: 'Done', exact: true }));
    await answerDiscard('Discard');
    expect(useUI.getState().sheet).toBeNull();
  });

  it('keeps a reminder draft when Escape or an event replacement is rejected', async () => {
    renderDetail();
    fireEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Keep this reminder' } });

    fireEvent.keyDown(document, { key: 'Escape' });
    await answerDiscard('Keep editing');
    expect(useUI.getState().sheet).toEqual({ kind: 'game', gameId: game.id });

    // Events are managed from the Game tab now.
    fireEvent.click(screen.getByRole('tab', { name: 'Game' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add event' }));
    await answerDiscard('Keep editing');
    expect(useUI.getState().sheet).toEqual({ kind: 'game', gameId: game.id });
    fireEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    expect(screen.getByLabelText('Reminder message')).toHaveValue('Keep this reminder');
  });

  it('closes after adding a reminder without asking to discard saved changes', () => {
    renderDetail();
    fireEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'Saved reminder' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add reminder', exact: true }));
    fireEvent.click(screen.getByRole('button', { name: 'Done', exact: true }));

    noQuestion();
    expect(useUI.getState().sheet).toBeNull();
    expect(useApp.getState().state.reminders).toEqual([
      expect.objectContaining({ message: 'Saved reminder', gameId: game.id }),
    ]);
  });

  it('protects reminder edits when another reminder is selected and clears the guard after saving', async () => {
    renderDetail();
    act(() => {
      useApp.getState().addReminder('First reminder', Date.now() + 3_600_000, game.id);
      useApp.getState().addReminder('Second reminder', Date.now() + 7_200_000, game.id);
    });
    fireEvent.click(screen.getByRole('tab', { name: 'Reminders' }));
    fireEvent.click(screen.getByRole('button', { name: 'Edit reminder First reminder' }));
    noQuestion();
    fireEvent.change(screen.getByLabelText('Reminder message'), { target: { value: 'First reminder edited' } });
    fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Second reminder' }));
    await answerDiscard('Keep editing');
    expect(screen.getByLabelText('Reminder message')).toHaveValue('First reminder edited');
    fireEvent.click(screen.getByRole('button', { name: 'Save reminder', exact: true }));
    fireEvent.click(screen.getByRole('button', { name: 'Edit reminder Second reminder' }));
    noQuestion();
    fireEvent.click(screen.getByRole('button', { name: 'Done', exact: true }));

    noQuestion();
    expect(useUI.getState().sheet).toBeNull();
    expect(useApp.getState().state.reminders[0]?.message).toBe('First reminder edited');
  });

  it('commits the nickname through the 300ms debounce', () => {
    vi.useFakeTimers();
    const updateGame = renderDetail();
    fireEvent.click(screen.getByRole('tab', { name: 'Game' }));
    const nickname = screen.getByLabelText('Nickname');

    expect(nickname).toHaveValue('Original account');
    fireEvent.change(nickname, { target: { value: 'Main EU' } });
    act(() => vi.advanceTimersByTime(299));
    expect(updateGame).not.toHaveBeenCalled();

    act(() => vi.advanceTimersByTime(1));
    expect(updateGame).toHaveBeenCalledWith(game.id, { accountLabel: 'Main EU' });
  });

  it("writes the server and its timezone for each of the game's servers", () => {
    const updateGame = renderDetail({ ...game, name: 'Genshin Impact', presetKey: 'genshin', short: 'Genshin' });
    fireEvent.click(screen.getByRole('tab', { name: 'Resets & resources', exact: true }));
    const pick = (name: string) => {
      fireEvent.keyDown(screen.getByRole('combobox', { name: 'Server' }), { key: 'Enter' });
      fireEvent.click(screen.getByRole('option', { name }));
    };

    pick('Europe (UTC+1)');
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { server: 'eu', tz: serverTz(1) });

    pick('America (UTC−5)');
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { server: 'na', tz: serverTz(-5) });

    pick('TW, HK, MO (UTC+8)');
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { server: 'tw', tz: serverTz(8) });
  });

  it('keeps an uncommon timezone selected and offers it with the others', () => {
    const updateGame = renderDetail({ ...game, tz: 'Pacific/Auckland' });
    fireEvent.click(screen.getByRole('tab', { name: 'Resets & resources', exact: true }));
    const server = screen.getByRole('combobox', { name: 'Server' });

    expect(server).toHaveTextContent('Pacific/Auckland');
    fireEvent.keyDown(server, { key: 'Enter' });
    expect(screen.getByRole('option', { name: 'Pacific/Auckland' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('option', { name: 'Japan (UTC+9)' }));
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { server: undefined, tz: 'Asia/Tokyo' });
  });
});

const syncedFields = ['name', 'accountLabel'] as const;

describe('Drafts preserve incoming sync changes', () => {
  it('does not write an untouched title when the game page closes', () => {
    const updateGame = vi.fn(originalUpdateGame);
    useApp.setState({ state: { ...emptyState(), games: [game] }, updateGame });
    const { unmount } = renderHook(() => useGameDraft(game, syncedFields, false, 0));
    act(() => useApp.setState({ state: { ...emptyState(), games: [{ ...game, name: 'Synced title' }] } }));
    unmount();
    expect(updateGame).not.toHaveBeenCalled();
    expect(useApp.getState().state.games[0]!.name).toBe('Synced title');
  });

  it('flushes only the field typed locally when another field changes remotely', () => {
    vi.useFakeTimers();
    const updateGame = vi.fn(originalUpdateGame);
    useApp.setState({ state: { ...emptyState(), games: [game] }, updateGame });
    const { result, unmount } = renderHook(() => useGameDraft(game, syncedFields));
    act(() => result.current.changeDraft('accountLabel', 'Local nickname'));
    act(() => useApp.setState({ state: { ...emptyState(), games: [{ ...game, name: 'Synced title' }] } }));
    unmount();
    expect(updateGame).toHaveBeenCalledExactlyOnceWith(game.id, { accountLabel: 'Local nickname' });
    expect(useApp.getState().state.games[0]!.name).toBe('Synced title');
  });
});
