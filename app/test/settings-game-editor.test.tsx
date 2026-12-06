import { fireEvent, render, screen } from '@testing-library/react';
import { emptyState, PRESETS, type Game } from '@memoria/shared';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { GameEditor } from '../src/components/settings/GameEditor';
import { useApp } from '../src/store';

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

function renderEditor(currentGame: Game = game, tab = 'Game') {
  const updateGame = vi.fn(originalUpdateGame);
  useApp.setState({
    state: { ...emptyState(), games: [currentGame] },
    updateGame,
  });
  const view = render(<GameEditor game={currentGame} />);
  if (tab !== 'Resets & resources') openTab(tab);
  return { ...view, updateGame };
}

/** The editor only mounts one panel, so a field off the Game tab needs its tab. */
function openTab(label: string) {
  fireEvent.click(screen.getByRole('tab', { name: label }));
}

afterEach(() => {
  vi.useRealTimers();
  useApp.setState({ state: emptyState(), updateGame: originalUpdateGame });
});

describe('Settings game editor text drafts', () => {
  it('does not offer card display toggles', () => {
    renderEditor();

    expect(screen.queryByText('Card display')).not.toBeInTheDocument();
    expect(screen.queryByText('Daily progress ring')).not.toBeInTheDocument();
    expect(screen.queryByText('Active events strip')).not.toBeInTheDocument();
  });

  it('commits an edited name on the keystroke, not on blur', () => {
    const { updateGame } = renderEditor();
    const name = screen.getByLabelText('Name', { selector: 'input' });

    // The preview, the sheet title and the roster row behind the sheet all
    // render this value, so waiting for blur showed three stale copies of it.
    fireEvent.change(name, { target: { value: 'Instant name' } });
    expect(updateGame).toHaveBeenCalledWith(game.id, { name: 'Instant name' });
  });

  it('commits the short label without waiting out a debounce', () => {
    vi.useFakeTimers();
    const { updateGame } = renderEditor();
    const short = screen.getByLabelText('Short name');

    fireEvent.change(short, { target: { value: 'NEW' } });
    expect(updateGame).toHaveBeenCalledWith(game.id, { short: 'NEW' });
  });

  it('flushes the latest notes when the editor unmounts', () => {
    const { unmount, updateGame } = renderEditor();
    openTab('Game');
    const notes = screen.getByLabelText('Notes');

    fireEvent.change(notes, { target: { value: 'Live notes' } });
    expect(updateGame).toHaveBeenCalledWith(game.id, { notes: 'Live notes' });

    fireEvent.change(notes, { target: { value: 'Live notes plus tail' } });
    unmount();

    expect(updateGame).toHaveBeenLastCalledWith(game.id, { notes: 'Live notes plus tail' });
  });

  it('does not lose a name typed immediately before unmount', () => {
    const { unmount, updateGame } = renderEditor();
    const name = screen.getByLabelText('Name', { selector: 'input' });

    fireEvent.change(name, { target: { value: 'Immediate unmount name' } });
    unmount();

    expect(updateGame).toHaveBeenCalledWith(game.id, { name: 'Immediate unmount name' });
  });
});

describe('Settings game editor tabs', () => {
  it('has four tabs, starts with resets and resources and wires the selected panel to its tab', () => {
    renderEditor(game, 'Resets & resources');
    expect(screen.getAllByRole('tab').map((tab) => tab.textContent)).toEqual([
      'Game',
      'Resets & resources',
      'Tasks',
      'Reminders',
    ]);
    const gameTab = screen.getByRole('tab', { name: 'Resets & resources' });

    expect(gameTab).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tabpanel')).toHaveAttribute('aria-labelledby', gameTab.id);
    expect(gameTab).toHaveAttribute('aria-controls', screen.getByRole('tabpanel').id);
    // Quick spends adjust energy and the server sets the resets, so all three share the tab.
    expect(screen.getByRole('heading', { name: 'Quick spend' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Server and resets' })).toBeInTheDocument();
    // The other tabs are not merely scrolled away — they are gone.
    expect(screen.queryByLabelText('New task name')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Name', { selector: 'input' })).not.toBeInTheDocument();

    openTab('Game');
    expect(screen.queryByRole('heading', { name: 'Server and resets' })).not.toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Quick spend' })).not.toBeInTheDocument();
    // Events moved to the Backlog; the Game tab keeps the game's own list and the way there.
    expect(screen.getAllByRole('heading', { name: 'Events' }).length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Manage events in Backlog' })).toBeInTheDocument();
  });

  it('keeps one tab stop and moves selection with the arrow keys', () => {
    renderEditor(game, 'Resets & resources');
    const tabs = screen.getAllByRole('tab');

    expect(tabs.filter((tab) => tab.tabIndex === 0)).toHaveLength(1);
    // Resets & resources, the second tab, is where the editor opens.
    fireEvent.keyDown(tabs[1]!, { key: 'ArrowRight' });
    expect(tabs[2]).toHaveAttribute('aria-selected', 'true');
    expect(tabs[2]).toHaveFocus();

    fireEvent.keyDown(tabs[2]!, { key: 'ArrowLeft' });
    fireEvent.keyDown(tabs[1]!, { key: 'ArrowLeft' });
    expect(tabs[0]).toHaveAttribute('aria-selected', 'true');

    // Wraps rather than dead-ending on the first tab.
    fireEvent.keyDown(tabs[0]!, { key: 'ArrowLeft' });
    expect(tabs[tabs.length - 1]).toHaveAttribute('aria-selected', 'true');
  });
});

describe('Settings game editor identity', () => {
  it('previews the name as it is typed, before the store is read back', () => {
    renderEditor();

    fireEvent.change(screen.getByLabelText('Name', { selector: 'input' }), { target: { value: 'Typed live' } });
    // The preview reads the draft, so the name is on screen in the same commit
    // as the keystroke rather than one store round trip later.
    expect(screen.getByText('Typed live')).toBeInTheDocument();
  });

  it('edits all three trio slots, including the accent gameRim reads', () => {
    const { updateGame } = renderEditor();

    fireEvent.change(screen.getByLabelText('Primary colour picker'), { target: { value: '#112233' } });
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { color: '#112233' });

    fireEvent.change(screen.getByLabelText('Secondary colour picker'), { target: { value: '#223344' } });
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { color2: '#223344' });

    fireEvent.change(screen.getByLabelText('Accent colour picker'), { target: { value: '#334455' } });
    expect(updateGame).toHaveBeenLastCalledWith(game.id, { color3: '#334455' });
  });

  it('restores the whole preset trio once confirmed', () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const { updateGame } = renderEditor({
      ...game,
      name: genshin.name,
      short: genshin.short,
      presetKey: genshin.key,
      color: '#ff0000',
      color2: undefined,
      color3: undefined,
    });

    fireEvent.click(screen.getByRole('button', { name: `Restore ${genshin.name} colours` }));
    // The colours the owner picked are only replaced on the second press.
    fireEvent.click(screen.getByRole('button', { name: 'Confirm: replace my colours' }));
    expect(updateGame).toHaveBeenLastCalledWith(game.id, {
      color: genshin.color,
      color2: genshin.color2,
      color3: genshin.color3,
    });
  });
});

describe('Settings game editor deletes', () => {
  it('asks before deleting a task and keeps it when the question is declined', () => {
    const task = { id: 't1', gameId: game.id, name: 'Daily run', cadence: 'daily' as const, sort: 0, updatedAt: 1 };
    const originalDeleteTask = useApp.getState().deleteTask;
    const deleteTask = vi.fn();
    useApp.setState({ state: { ...emptyState(), games: [game], tasks: [task as never] }, deleteTask });
    render(<GameEditor game={game} initialSection="tasks" />);
    fireEvent.click(screen.getByRole('button', { name: /^Daily run/ }));

    fireEvent.click(screen.getByRole('button', { name: 'Delete task Daily run' }));
    expect(deleteTask).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole('button', { name: 'Keep task Daily run' }));
    expect(screen.getByRole('button', { name: 'Delete task Daily run' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Delete task Daily run' }));
    fireEvent.click(screen.getByRole('button', { name: 'Confirm delete task Daily run' }));
    expect(deleteTask).toHaveBeenCalledWith('t1');
    useApp.setState({ deleteTask: originalDeleteTask });
  });
});
