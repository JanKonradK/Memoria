import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { emptyState } from '@memoria/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame, makeResource, makeSnapshot, makeTask } from '../../shared/test/helpers';
import { CommandPalette, matchesCommand } from '../src/components/workspace/CommandPalette';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

vi.mock('../src/data/quest-catalogs', () => ({
  useQuestCatalogs: () => ({}),
  useQuestCatalog: () => null,
  loadQuestCatalog: async () => null,
}));

// Sunday 6 Dec 2026, 12:00 UTC.
const NOW = Date.UTC(2026, 11, 6, 12);

function seed() {
  useApp.setState({
    loaded: true,
    state: {
      ...emptyState(),
      settings: { ...emptyState().settings, localTz: 'UTC' },
      games: [
        makeGame({ id: 'gi', name: 'Genshin Impact', short: 'Genshin', presetKey: 'genshin', tz: 'Etc/GMT-8' }),
        makeGame({ id: 'hsr', name: 'Honkai: Star Rail', short: 'HSR', presetKey: 'hsr', tz: 'Etc/GMT-8', sort: 1 }),
      ],
      resources: [makeResource({ id: 'resin', gameId: 'gi', name: 'Original Resin' })],
      snapshots: [makeSnapshot({ id: 's', resourceId: 'resin', value: 20, takenAt: NOW })],
      tasks: [makeTask({ id: 'daily', gameId: 'gi', name: 'Commissions' })],
      chips: [{ id: 'chip', gameId: 'gi', label: 'Ley line', delta: -40, sort: 0, updatedAt: 1 }],
    },
  });
}

function open() {
  const onClose = vi.fn();
  render(
    <TooltipProvider>
      <CommandPalette open onClose={onClose} now={NOW} />
    </TooltipProvider>,
  );
  return { onClose, input: screen.getByRole('combobox', { name: 'Command' }) };
}

const nextFrame = () =>
  act(async () => {
    await new Promise((resolve) => requestAnimationFrame(resolve));
  });

const scrollIntoView = vi.fn();
beforeEach(() => {
  seed();
  useUI.setState({ undoNotice: null, tab: 'backlog', paletteOpen: true, drawerOpen: false, sheet: null });
  scrollIntoView.mockClear();
  Element.prototype.scrollIntoView = scrollIntoView;
});
afterEach(() => {
  delete (Element.prototype as Partial<Element>).scrollIntoView;
});

describe('matchesCommand', () => {
  it('matches every word anywhere in the label, detail or keywords', () => {
    const command = { label: 'Complete Commissions', detail: 'Genshin', keywords: 'daily tick' };
    expect(matchesCommand(command, 'genshin daily')).toBe(true);
    expect(matchesCommand(command, 'commis tick')).toBe(true);
    expect(matchesCommand(command, 'hsr')).toBe(false);
    expect(matchesCommand(command, '')).toBe(true);
  });
});

describe('CommandPalette', () => {
  it('goes to a place', () => {
    const { input, onClose } = open();
    fireEvent.change(input, { target: { value: 'today' } });
    const option = screen.getByRole('option', { name: /Go to Today/ });
    expect(option).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(useUI.getState().tab).toBe('today');
    expect(onClose).toHaveBeenCalled();
  });

  it('moves the active option with the arrow keys and opens a drawer a frame after closing', async () => {
    const { input, onClose } = open();
    fireEvent.change(input, { target: { value: 'hsr drawer' } });
    expect(screen.getAllByRole('option')).toHaveLength(1);
    fireEvent.keyDown(input, { key: 'ArrowDown' });
    fireEvent.keyDown(input, { key: 'Enter' });
    // The palette closes first, so its focus return cannot take focus back from the drawer.
    expect(onClose).toHaveBeenCalled();
    expect(useUI.getState().drawerOpen).toBe(false);
    await nextFrame();
    expect(useUI.getState()).toMatchObject({ drawerOpen: true, drawerGameId: 'hsr' });
  });

  it('jumps with Home, End, Page Up and Page Down, and scrolls only for the keyboard', () => {
    const { input } = open();
    const options = () => screen.getAllByRole('option');
    const selected = () => options().findIndex((option) => option.getAttribute('aria-selected') === 'true');
    const count = options().length;
    expect(count).toBeGreaterThan(6);

    fireEvent.keyDown(input, { key: 'End' });
    expect(selected()).toBe(count - 1);
    expect(scrollIntoView).toHaveBeenLastCalledWith({ block: 'nearest', behavior: 'auto' });
    expect(scrollIntoView.mock.instances.at(-1)).toBe(options()[count - 1]);
    fireEvent.keyDown(input, { key: 'Home' });
    expect(selected()).toBe(0);
    fireEvent.keyDown(input, { key: 'PageDown' });
    expect(selected()).toBe(5);
    fireEvent.keyDown(input, { key: 'PageUp' });
    expect(selected()).toBe(0);
    fireEvent.keyDown(input, { key: 'PageUp' });
    expect(selected()).toBe(0);
    expect(input).toHaveAttribute('aria-activedescendant', options()[0]!.id);

    const calls = scrollIntoView.mock.calls.length;
    fireEvent.mouseMove(options()[3]!);
    expect(selected()).toBe(3);
    expect(scrollIntoView).toHaveBeenCalledTimes(calls);
  });

  it('leaves keys to an input method while it composes', () => {
    const { input } = open();
    fireEvent.keyDown(input, { key: 'ArrowDown', isComposing: true });
    fireEvent.keyDown(input, { key: 'ArrowDown', keyCode: 229 });
    expect(screen.getAllByRole('option')[0]).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(input, { key: 'Enter', keyCode: 229 });
    expect(useUI.getState().tab).toBe('backlog');
  });

  it('groups options under one heading each, in a fixed order, as valid listbox groups', () => {
    const { input } = open();
    expect(input).toHaveAttribute('type', 'search');
    const listbox = screen.getByRole('listbox', { name: 'Commands' });
    const groups = within(listbox).getAllByRole('group');
    expect(
      groups
        .map((group) => group.getAttribute('aria-labelledby'))
        .map((id) => document.getElementById(id!)!.textContent),
    ).toEqual(['Places', 'Games', 'Actions', 'Create']);
    expect(within(groups[0]!).getAllByRole('option')[0]).toHaveTextContent('Go to Today');
    // Every option is in a group, and each option id is its place in the one list.
    const options = within(listbox).getAllByRole('option');
    options.forEach((option, index) => {
      expect(option.closest('[role="group"]')).not.toBeNull();
      expect(option.id).toMatch(new RegExp(`-${index}$`));
    });
    expect(listbox.querySelector('.ws-palette-group')).toBeNull();
  });

  it('goes to Notes', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'notes' } });
    fireEvent.click(screen.getByRole('option', { name: 'Go to Notes' }));
    expect(useUI.getState()).toMatchObject({ tab: 'backlog', backlogPreset: 'notes' });
  });

  it('opens a Settings section by a word it answers to', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'theme' } });
    fireEvent.click(screen.getByRole('option', { name: 'Settings · Appearance' }));
    expect(useUI.getState()).toMatchObject({ tab: 'settings', settingsSection: 'appearance' });
  });

  it('opens a Create sheet only after the palette has closed', async () => {
    const { input, onClose } = open();
    fireEvent.change(input, { target: { value: 'reminder' } });
    const option = screen.getByRole('option', { name: 'New reminder' });
    expect(option).toHaveAttribute('data-group', 'Create');
    fireEvent.click(option);
    expect(onClose).toHaveBeenCalled();
    expect(useUI.getState().sheet).toBeNull();
    await nextFrame();
    expect(useUI.getState().sheet).toEqual({ kind: 'reminder' });
  });

  it('labels spending as the amount it takes, not an instruction', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'ley line' } });
    const option = screen.getByRole('option', { name: /Original Resin/ });
    expect(option).toHaveTextContent('−40 Original Resin · Genshin');
    expect(option).not.toHaveTextContent(/Spend/);
  });

  it('ticks a daily with Undo', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'complete commissions' } });
    fireEvent.click(screen.getByRole('option', { name: /Complete Commissions/ }));
    expect(useApp.getState().state.completions.filter((row) => row.done)).toHaveLength(1);
    expect(useUI.getState().undoNotice?.text).toBe('Commissions done');
  });

  it('runs a typed sentence that sets energy, with Undo', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'Genshin resin 140' } });
    const entry = screen.getAllByRole('option')[0]!;
    expect(entry).toHaveTextContent('Set Genshin Original Resin to 140/200');
    expect(entry).toHaveAttribute('data-group', 'Entry');
    fireEvent.keyDown(input, { key: 'Enter' });
    const latest = useApp.getState().state.snapshots.find((snap) => snap.value === 140);
    expect(latest).toBeDefined();
    expect(useUI.getState().undoNotice?.text).toBe('Set Genshin Original Resin to 140/200');
  });

  it('previews an event end on the server and local clocks before adding it', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'HSR banner ends Tue 18:00' } });
    const entry = screen.getAllByRole('option')[0]!;
    expect(within(entry).getByText('Add Banner')).toBeInTheDocument();
    expect(entry).toHaveTextContent('Ends Tue 8 Dec 18:00 server · Tue 8 Dec 10:00 your time');
    act(() => {
      fireEvent.keyDown(input, { key: 'Enter' });
    });
    const added = useApp.getState().state.events.find((event) => event.name === 'Banner');
    expect(added).toMatchObject({ gameId: 'hsr', type: 'banner', end: Date.UTC(2026, 11, 8, 10) });
    expect(useUI.getState().undoNotice?.text).toBe('Added Banner');
  });

  it('says when nothing matches', () => {
    const { input } = open();
    fireEvent.change(input, { target: { value: 'zzzzqqq' } });
    expect(screen.getByText('Nothing matches.')).toBeInTheDocument();
  });
});

describe('wiring', () => {
  const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8');

  it('stays a lazy chunk opened with Ctrl+K, and is listed with the shortcuts', () => {
    const app = read('../src/App.tsx');
    expect(app).toMatch(/lazy\(\(\) =>\s*import\('\.\/components\/workspace\/CommandPalette'\)/);
    expect(app).not.toMatch(/^import .*CommandPalette/m);
    expect(app).toMatch(/event\.key\.toLowerCase\(\) !== 'k'/);
    expect(read('../src/components/ShortcutsSheet.tsx')).toMatch(/keys: \['Ctrl', 'K'\]/);
  });
});
