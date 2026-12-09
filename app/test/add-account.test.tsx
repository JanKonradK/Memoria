import { fireEvent, render, screen, within } from '@testing-library/react';
import { effectiveResourceKind, emptyState, PRESETS } from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const idb = vi.hoisted(() => new Map<string, unknown>());

vi.mock('idb-keyval', () => ({
  get: vi.fn(async (key: string) => idb.get(key)),
  getMany: vi.fn(async (keys: string[]) => keys.map((key) => idb.get(key))),
  setMany: vi.fn(async (entries: [string, unknown][]) => {
    for (const [key, value] of entries) idb.set(key, value);
  }),
  delMany: vi.fn(async (keys: string[]) => {
    for (const key of keys) idb.delete(key);
  }),
  set: vi.fn(async (key: string, value: unknown) => {
    idb.set(key, value);
  }),
  del: vi.fn(async (key: string) => {
    idb.delete(key);
  }),
}));

import { AddGameSheet } from '../src/components/AddGame';
import { flushPersist, useApp } from '../src/store';
import { useUI } from '../src/ui-store';

/** Drop everything the module-level store holds so nothing leaks between tests. */
async function freshStore(): Promise<void> {
  await flushPersist();
  idb.clear();
  useApp.setState({ state: emptyState(), loaded: false, loadError: '' });
  await useApp.getState().load();
}

describe('Moving between the game picker and a form', () => {
  beforeEach(async () => {
    idb.clear();
    await freshStore();
  });

  it('lands on the first field with a mouse and keyboard, and Back lands on the game that was opened', () => {
    const fine = window.matchMedia;
    window.matchMedia = ((query: string) => ({
      ...fine(query),
      matches: query.includes('pointer: fine') || fine(query).matches,
    })) as typeof window.matchMedia;
    try {
      render(<AddGameSheet open />);
      const preset = PRESETS[1]!;
      fireEvent.click(screen.getByRole('button', { name: new RegExp(preset.name) }));
      expect(screen.getByLabelText(/^Nickname/)).toHaveFocus();
      fireEvent.click(screen.getByRole('button', { name: '← Back' }));
      const row = document.querySelector<HTMLElement>(`[data-preset="${preset.key}"]`);
      expect(row).not.toBeNull();
      expect(row).toHaveFocus();
    } finally {
      window.matchMedia = fine;
    }
  });

  it('on touch, lands on the step rather than opening the keyboard', () => {
    render(<AddGameSheet open />);
    const preset = PRESETS[0]!;
    fireEvent.click(screen.getByRole('button', { name: new RegExp(preset.name) }));
    expect(screen.getByLabelText(/^Nickname/)).not.toHaveFocus();
    expect(document.activeElement?.className).toMatch(/row-arrive/);
  });

  it('adds a custom game from its own form with Enter', () => {
    render(<AddGameSheet open />);
    const form = screen.getByRole('form', { name: 'Custom game name' });
    fireEvent.change(within(form).getByRole('textbox'), { target: { value: 'Wuthering Waves' } });
    expect(within(form).getByRole('button', { name: 'Add custom game' })).toHaveAttribute('type', 'submit');
    fireEvent.submit(form);
    const added = useApp.getState().state.games.find((game) => game.name === 'Wuthering Waves');
    expect(added).toBeDefined();
    expect(useUI.getState().sheet).toEqual({ kind: 'game', gameId: added!.id });
  });
});

describe('Add another account', () => {
  beforeEach(async () => {
    idb.clear();
    await freshStore();
  });

  it('creates a distinct preset account without inventing an energy reading', () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const firstId = useApp.getState().addGameFromPreset(genshin, {
      accountLabel: 'Main EU',
      tz: 'Etc/GMT+5',
    });

    render(<AddGameSheet open />);
    // Match on the account label: the preset grid below has its own Genshin
    // button, so /Genshin Impact/ alone is ambiguous.
    fireEvent.click(screen.getByRole('button', { name: /Main EU/ }));
    fireEvent.change(screen.getByLabelText(/^Nickname/), { target: { value: 'Alt NA' } });
    fireEvent.change(screen.getByLabelText(/^Short name/), { target: { value: 'G2' } });
    // No server is assumed for the new account; it waits for one.
    expect(screen.getByRole('button', { name: 'Add account' })).toBeDisabled();
    fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Enter' });
    fireEvent.click(screen.getByRole('option', { name: 'America (UTC−5)' }));
    // Enter in a field commits, the same as the button.
    fireEvent.submit(screen.getByLabelText(/^Short name/).closest('form')!);

    const state = useApp.getState().state;
    const accounts = state.games.filter((game) => !game.deleted && game.presetKey === genshin.key);
    expect(accounts).toHaveLength(2);
    expect(accounts).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ id: firstId, name: genshin.name, presetKey: genshin.key }),
        expect.objectContaining({
          name: genshin.name,
          presetKey: genshin.key,
          short: 'G2',
          accountLabel: 'Alt NA',
          tz: 'Etc/GMT+5',
        }),
      ]),
    );
    // Rule changed by owner decision: a regen resource is seeded at 0 so the card
    // counts from first sight. Two accounts of a preset with two regen resources
    // therefore hold four seeds, and every one of them reads zero — the seed is a
    // starting point, never an invented reading.
    const regenIds = new Set(
      state.resources
        .filter((resource) => !resource.deleted && effectiveResourceKind(resource) === 'regen')
        .map((resource) => resource.id),
    );
    expect(state.snapshots).toHaveLength(regenIds.size);
    expect(state.snapshots.every((snapshot) => snapshot.value === 0)).toBe(true);

    const accountIds = accounts.map((game) => game.id);
    useApp.getState().replaceState({
      ...state,
      tasks: state.tasks.filter((task) => !accountIds.includes(task.gameId)),
    });

    expect(useApp.getState().addMissingPresetTasksEverywhere()).toBe(genshin.tasks.length * 2);
    for (const gameId of accountIds) {
      expect(
        useApp
          .getState()
          .state.tasks.filter((task) => task.gameId === gameId && !task.deleted)
          .map((task) => task.name),
      ).toEqual(genshin.tasks.map((task) => task.name));
    }
  });
});

describe('Add a game', () => {
  beforeEach(async () => {
    idb.clear();
    await freshStore();
  });

  it('starts each game clean, and Back drops what was typed', () => {
    render(<AddGameSheet open />);
    fireEvent.click(screen.getByRole('button', { name: /^Genshin Impact/ }));
    fireEvent.change(screen.getByLabelText(/^Nickname/), { target: { value: 'Main EU' } });
    fireEvent.change(screen.getAllByRole('spinbutton')[0]!, { target: { value: '999' } });
    fireEvent.click(screen.getByRole('button', { name: '← Back' }));

    fireEvent.click(screen.getByRole('button', { name: /^Honkai: Star Rail/ }));
    expect(screen.getByLabelText(/^Nickname/)).toHaveValue('');
    const hsr = PRESETS.find((preset) => preset.key === 'hsr')!;
    expect(screen.getAllByRole('spinbutton')[0]).toHaveValue(hsr.resources[0]!.cap);
  });

  it('picks the only server for a single-server game, so Add is ready', () => {
    const uma = PRESETS.find((preset) => preset.key === 'uma')!;
    render(<AddGameSheet open />);
    fireEvent.click(screen.getByRole('button', { name: new RegExp(`^${uma.name}`) }));
    const add = screen.getByRole('button', { name: `Add ${uma.short}` });
    expect(add).toBeEnabled();
    fireEvent.submit(add.closest('form')!);
    expect(useApp.getState().state.games.filter((game) => !game.deleted && game.presetKey === 'uma')).toHaveLength(1);
  });
});

it('closes without asking when a game was only opened to look at', () => {
  useUI.setState({ sheet: { kind: 'addGame' } });
  render(<AddGameSheet open />);
  fireEvent.click(screen.getByRole('button', { name: /^Genshin Impact/ }));
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(useUI.getState().sheet).toBeNull();
});
