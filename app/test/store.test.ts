import {
  achievementState,
  effectiveCountTarget,
  eventStatus,
  emptyHistory,
  emptyState,
  latestSnapshots,
  mergeState,
  PRESETS,
  projectEnergy,
  safeParseAppState,
  TOMBSTONE_RETENTION_MS,
} from '@memoria/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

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
  keys: vi.fn(async () => [...idb.keys()]),
}));

import { closeTabSyncForTest, flushPersist, useApp } from '../src/store';
import { get as idbGet, getMany as idbGetMany, set as idbSet, setMany as idbSetMany } from 'idb-keyval';
import { SEED_UPDATED } from '../src/data/seed-events';
import { dirtySlices, SLICE_KEYS } from '../src/state-slices';
import { storedDocument } from './stored-document';

const IDB_KEY = 'memoria-state';

/** Stores `document` as builds before the sliced layout did: under one key, with no slices. */
function putSingleKeyDocument(document: unknown): void {
  for (const key of SLICE_KEYS) idb.delete(key);
  idb.set(IDB_KEY, document);
}

/** Stores `document` in the current sliced layout. */
function putSlicedDocument(document: AppState): void {
  idb.delete(IDB_KEY);
  for (const [key, value] of dirtySlices(document, null)) idb.set(key, value);
}

const hasStoredDocument = () => storedDocument(idb) !== undefined;

/** Drop everything the module-level store holds so nothing leaks between tests. */
async function freshStore(): Promise<void> {
  closeTabSyncForTest();
  await flushPersist();
  idb.clear();
  useApp.setState({ state: emptyState(), loaded: false, loadError: '', syncStatus: 'idle', syncError: '' });
  await useApp.getState().load();
}

/**
 * `addBlankGame` already creates a default 'Energy' resource (cap 100, regen 6),
 * so patch THAT row rather than adding a second one — otherwise every lookup
 * silently targets the default and the assertions test nothing.
 */
function addGameWithResource(cap = 100, regenMinutes = 8, reserveCap = 0) {
  const gameId = useApp.getState().addBlankGame('Test game');
  const resource = useApp.getState().state.resources.find((r) => r.gameId === gameId && !r.deleted)!;
  useApp.getState().upsertResource({ id: resource.id, gameId, cap, regenMinutes, reserveCap });
  return { gameId, resourceId: resource.id };
}

/**
 * Snapshots are ordered by `takenAt`, so two writes inside the same millisecond
 * tie-break arbitrarily. Real interactions are milliseconds apart; step the clock
 * so "latest" is unambiguous instead of depending on how fast the test machine is.
 */
function writeEnergy(resourceId: string, value: number, reserve?: number): void {
  vi.advanceTimersByTime(1_000);
  useApp.getState().setEnergy(resourceId, value, reserve);
}

beforeEach(async () => {
  idb.clear();
  localStorage.clear();
  await freshStore();
  vi.useFakeTimers();
});

afterEach(() => {
  vi.clearAllTimers();
  vi.useRealTimers();
});

it('skips storage, subscribers, and sync for unchanged mutations but still saves real edits', async () => {
  await flushPersist();
  vi.mocked(idbSet).mockClear();
  vi.mocked(idbSetMany).mockClear();
  const subscriber = vi.fn();
  const announce = vi.fn();
  const unsubscribe = useApp.subscribe(subscriber);
  document.addEventListener('tg-mutated', announce);
  try {
    useApp.getState().batch((state) => state);
    useApp.getState().setEnergy('missing-resource', 10);
    await flushPersist();
    expect(idbSet).not.toHaveBeenCalled();
    expect(idbSetMany).not.toHaveBeenCalled();
    expect(subscriber).not.toHaveBeenCalled();
    expect(announce).not.toHaveBeenCalled();

    useApp.getState().addBlankGame('Saved game');
    await flushPersist();
    // A first save writes every collection and the layout marker, in one transaction.
    expect(idbSetMany).toHaveBeenCalledTimes(1);
    const first = new Map(vi.mocked(idbSetMany).mock.calls[0]![0] as [string, unknown][]);
    expect(first.get('memoria-s:games')).toEqual(useApp.getState().state.games);
    expect([...first.keys()].sort()).toEqual([...SLICE_KEYS].sort());
    expect((storedDocument(idb) as Record<string, unknown>).localHistory).toBeUndefined();
    expect(idbSet).toHaveBeenCalledTimes(1);
    expect(idbSet).toHaveBeenCalledWith(
      'memoria-history',
      expect.objectContaining({ journal: useApp.getState().history.journal }),
    );
    expect(subscriber).toHaveBeenCalledTimes(1);
    expect(announce).toHaveBeenCalledTimes(1);
    expect(storedDocument(idb)).toEqual(expect.objectContaining({ games: useApp.getState().state.games }));

    // After that, an edit rewrites only the collections it changed.
    vi.mocked(idbSetMany).mockClear();
    useApp.getState().updateGame(useApp.getState().state.games[0]!.id, { name: 'Renamed' });
    await flushPersist();
    expect(idbSetMany).toHaveBeenCalledWith([['memoria-s:games', useApp.getState().state.games]]);
  } finally {
    unsubscribe();
    document.removeEventListener('tg-mutated', announce);
  }
});

it('saves an edit that only reorders rows without rewriting the history blob', async () => {
  useApp.getState().addBlankGame('First');
  useApp.getState().addBlankGame('Second');
  await flushPersist();
  const history = useApp.getState().history;
  vi.mocked(idbSet).mockClear();
  vi.mocked(idbSetMany).mockClear();
  useApp.getState().batch((state) => ({ ...state, games: [...state.games].reverse() }));
  await flushPersist();
  expect(useApp.getState().history).toBe(history);
  expect(idbSetMany).toHaveBeenCalledWith([['memoria-s:games', useApp.getState().state.games]]);
  expect(idbSet).not.toHaveBeenCalledWith('memoria-history', expect.anything());
});

it('keeps a just-entered value when Refresh runs before the pending save', async () => {
  const { resourceId } = addGameWithResource();
  await flushPersist();
  writeEnergy(resourceId, 37);
  await useApp.getState().load();
  expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(37);
});

it('keeps failed writes for retry and keeps the current view during a failed refresh', async () => {
  const { resourceId } = addGameWithResource();
  await flushPersist();
  writeEnergy(resourceId, 37);
  vi.mocked(idbSetMany).mockRejectedValueOnce(new Error('Storage full'));
  await useApp.getState().load();
  expect(useApp.getState().loaded).toBe(true);
  expect(useApp.getState().loadError).toBe('');
  expect(useApp.getState().saveError).toBe('Storage full');
  expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(37);
  await flushPersist();
  expect(useApp.getState().saveError).toBe('');
  await useApp.getState().load();
  expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(37);
});

it('serializes overlapping saves and writes the newest edit last', async () => {
  const { resourceId } = addGameWithResource();
  await flushPersist();
  let release!: () => void;
  const delayed = new Promise<void>((resolve) => {
    release = resolve;
  });
  vi.mocked(idbSetMany).mockImplementationOnce(async (entries) => {
    await delayed;
    for (const [key, value] of entries) idb.set(String(key), value);
  });
  writeEnergy(resourceId, 37);
  const first = flushPersist();
  writeEnergy(resourceId, 62);
  const second = flushPersist();
  release();
  await Promise.all([first, second]);
  await useApp.getState().load();
  expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(62);
});

it('does not restore cleared data when an older load finishes late', async () => {
  useApp.getState().addBlankGame('To be cleared');
  await flushPersist();
  const old = SLICE_KEYS.map((key) => idb.get(key));
  let release!: (value: unknown[]) => void;
  let started!: () => void;
  const reading = new Promise<void>((resolve) => {
    started = resolve;
  });
  vi.mocked(idbGetMany).mockImplementationOnce(() => {
    started();
    return new Promise((resolve) => {
      release = resolve;
    });
  });
  const load = useApp.getState().load();
  await reading;
  await useApp.getState().clearLocalData();
  release(old);
  await load;
  await flushPersist();
  expect(useApp.getState().state.games).toEqual([]);
  expect(hasStoredDocument()).toBe(false);
});

it('retains an over-capacity edit in memory without truncating the last saved copy', async () => {
  useApp.getState().addBlankGame('Saved game');
  await flushPersist();
  const saved = useApp.getState().state;
  const disk = storedDocument(idb);
  useApp.getState().replaceState({
    ...saved,
    games: Array.from({ length: 101 }, (_, i) => ({ ...saved.games[0]!, id: `game-${i}` })),
  });
  await expect(flushPersist()).rejects.toThrow('limit');
  expect(useApp.getState().state.games).toHaveLength(101);
  expect(useApp.getState().saveError).toContain('limit');
  expect(storedDocument(idb)).toEqual(disk);
  useApp.getState().replaceState(saved);
  await flushPersist();
});

describe('local load validation', () => {
  it('leaves newer stored data untouched and asks for an app update', async () => {
    const future = { ...emptyState(), schemaVersion: 999, futureField: 'keep me' };
    putSingleKeyDocument(future);
    await useApp.getState().load();
    await flushPersist();
    expect(useApp.getState().loaded).toBe(false);
    expect(useApp.getState().loadError).toMatch(/newer version/);
    expect(storedDocument(idb)).toEqual(future);
  });

  it('repairs a malformed document row-wise and writes the valid result back', async () => {
    const source = useApp.getState();
    const gameId = source.addBlankGame('Stored');
    await flushPersist();
    const raw = {
      ...useApp.getState().state,
      games: [
        { ...useApp.getState().state.games[0]!, monthlyResetDay: 31 },
        { ...useApp.getState().state.games[0]!, id: '', name: 'Broken' },
      ],
    };
    putSingleKeyDocument(raw);

    await useApp.getState().load();

    const loaded = useApp.getState().state;
    expect(loaded.games).toHaveLength(1);
    expect(loaded.games[0]).toMatchObject({ id: gameId, monthlyResetDay: 28 });
    expect(loaded.resources.some((resource) => resource.gameId === gameId)).toBe(true);

    await flushPersist();
    const persisted = storedDocument(idb);
    expect(safeParseAppState(persisted).success).toBe(true);
    expect((persisted as typeof loaded).games[0]!.monthlyResetDay).toBe(28);
  });

  it('seeds a missing regen snapshot when an older document loads', async () => {
    const gameId = useApp.getState().addBlankGame('Stored without a reading');
    await flushPersist();
    const resource = useApp.getState().state.resources.find((item) => item.gameId === gameId)!;
    putSingleKeyDocument({ ...useApp.getState().state, snapshots: [] });

    await useApp.getState().load();

    expect(latestSnapshots(useApp.getState().state.snapshots).get(resource.id)).toMatchObject({
      resourceId: resource.id,
      value: 0,
    });
  });

  it('carries every preset trio member onto the game, accent included', () => {
    // `gameRim` prefers the accent, so a dropped `color3` is not a cosmetic
    // loss — it is the badge edge and the card rim falling back to a colour the
    // owner did not choose for that job. Seven of the nine presets ship an
    // accent that differs from their secondary, so this is checked across all
    // of them rather than on one game that might happen to agree.
    for (const preset of PRESETS) {
      const gameId = useApp.getState().addGameFromPreset(preset, {});
      const game = useApp.getState().state.games.find((candidate) => candidate.id === gameId)!;
      expect({ color: game.color, color2: game.color2, color3: game.color3 }).toEqual({
        color: preset.color,
        color2: preset.color2,
        color3: preset.color3,
      });
    }
  });

  it('migrates an old preset Genshin color only once', async () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const gameId = useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    const state = useApp.getState().state;
    const originalUpdatedAt = 1_700_000_000_000;
    putSingleKeyDocument({
      ...state,
      games: state.games.map((game) =>
        game.id === gameId ? { ...game, presetKey: undefined, color: '#fefef3', updatedAt: originalUpdatedAt } : game,
      ),
    });

    vi.setSystemTime(originalUpdatedAt + 1_000);
    await useApp.getState().load();
    const migrated = useApp.getState().state.games.find((game) => game.id === gameId)!;
    expect(migrated.color).toBe('#f8efdb');
    expect(migrated.updatedAt).toBeGreaterThan(originalUpdatedAt);

    const firstUpdatedAt = migrated.updatedAt;
    await flushPersist();
    vi.advanceTimersByTime(1_000);
    await useApp.getState().load();
    expect(useApp.getState().state.games.find((game) => game.id === gameId)?.updatedAt).toBe(firstUpdatedAt);
  });

  it('leaves a user-selected Genshin color unchanged', async () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const gameId = useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    const state = useApp.getState().state;
    putSingleKeyDocument({
      ...state,
      games: state.games.map((game) => (game.id === gameId ? { ...game, color: '#123456' } : game)),
    });

    await useApp.getState().load();

    expect(useApp.getState().state.games.find((game) => game.id === gameId)?.color).toBe('#123456');
  });

  it('migrates a stored GI badge once', async () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const gameId = useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    const state = useApp.getState().state;
    const originalUpdatedAt = 1_700_000_000_000;
    putSingleKeyDocument({
      ...state,
      games: state.games.map((game) =>
        game.id === gameId ? { ...game, presetKey: undefined, short: 'GI', updatedAt: originalUpdatedAt } : game,
      ),
    });

    vi.setSystemTime(originalUpdatedAt + 1_000);
    await useApp.getState().load();
    const migrated = useApp.getState().state.games.find((game) => game.id === gameId)!;
    expect(migrated.short).toBe('Genshin');
    expect(migrated.updatedAt).toBeGreaterThan(originalUpdatedAt);

    const firstUpdatedAt = migrated.updatedAt;
    await flushPersist();
    vi.advanceTimersByTime(1_000);
    await useApp.getState().load();
    expect(useApp.getState().state.games.find((game) => game.id === gameId)?.updatedAt).toBe(firstUpdatedAt);
  });

  it('leaves a customised GI-EU badge unchanged', async () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const gameId = useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    const state = useApp.getState().state;
    putSingleKeyDocument({
      ...state,
      games: state.games.map((game) => (game.id === gameId ? { ...game, short: 'GI-EU' } : game)),
    });

    await useApp.getState().load();

    expect(useApp.getState().state.games.find((game) => game.id === gameId)?.short).toBe('GI-EU');
  });
});

describe('automatic seed import', () => {
  it('seeds a new preset game and a second account without loading', () => {
    vi.setSystemTime(new Date('2026-08-07T12:00:00Z'));
    const lads = PRESETS.find((preset) => preset.key === 'lads')!;
    const firstId = useApp.getState().addGameFromPreset(lads, {});
    const secondId = useApp.getState().addGameFromPreset(lads, { accountLabel: 'Second' });
    const state = useApp.getState().state;

    for (const gameId of [firstId, secondId]) {
      const seeded = state.events.filter((event) => event.gameId === gameId && !event.deleted);
      expect(seeded.length).toBeGreaterThan(0);
      expect(seeded.every((event) => event.sourceKey?.startsWith('seed:lads:'))).toBe(true);
    }
    expect(state.settings.seedImportedVersion).toBe(SEED_UPDATED);
  });

  it('does not duplicate immediate seeds when the store reloads', async () => {
    vi.setSystemTime(new Date('2026-08-07T12:00:00Z'));
    const lads = PRESETS.find((preset) => preset.key === 'lads')!;
    const gameId = useApp.getState().addGameFromPreset(lads, {});
    const before = useApp
      .getState()
      .state.events.filter((event) => event.gameId === gameId)
      .map((event) => event.sourceKey)
      .sort();

    await flushPersist();
    await useApp.getState().load();

    const after = useApp
      .getState()
      .state.events.filter((event) => event.gameId === gameId)
      .map((event) => event.sourceKey)
      .sort();
    expect(after).toEqual(before);
    expect(new Set(after).size).toBe(after.length);
  });

  it('does not resurrect a tombstoned seeded event', async () => {
    vi.setSystemTime(new Date('2026-07-21T12:00:00Z'));
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    await useApp.getState().load();
    const seeded = useApp.getState().state.events.find((event) => event.sourceKey)!;

    useApp.getState().deleteEvent(seeded.id);
    await flushPersist();
    await useApp.getState().load();

    const matching = useApp.getState().state.events.filter((event) => event.sourceKey === seeded.sourceKey);
    expect(matching).toHaveLength(1);
    expect(matching[0]?.deleted).toBe(true);
  });

  it('does not refresh a hand-edited seed at an unchanged seed version', async () => {
    vi.setSystemTime(new Date('2026-07-21T12:00:00Z'));
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    useApp.getState().addGameFromPreset(genshin, {});
    await flushPersist();
    await useApp.getState().load();
    expect(useApp.getState().state.settings.seedImportedVersion).toBe(SEED_UPDATED);
    const seeded = useApp.getState().state.events.find((event) => event.sourceKey)!;

    useApp.getState().upsertEvent({ id: seeded.id, gameId: seeded.gameId, name: 'My custom event name' });
    useApp.getState().addGameFromPreset(genshin, { accountLabel: 'Second' });
    expect(useApp.getState().state.events.find((event) => event.id === seeded.id)?.name).toBe('My custom event name');
    await flushPersist();
    await useApp.getState().load();

    expect(useApp.getState().state.events.find((event) => event.id === seeded.id)?.name).toBe('My custom event name');
  });
});

describe('legacy document adoption', () => {
  // Builds that had accounts stored each identity under `void-state::user:<id>`
  // and reserved the bare key for local mode. Reading only the bare key would
  // show an upgrading user a first run while their real data sat one key away.
  // Built through the store so the fixture is a genuinely valid document rather
  // than a hand-written literal that normalizeState might quietly repair.
  async function doc(names: string[]): Promise<unknown> {
    await freshStore();
    for (const name of names) useApp.getState().addBlankGame(name);
    await flushPersist();
    const built = storedDocument(idb);
    idb.clear();
    return built;
  }

  it('adopts an identity-scoped document when no unscoped one exists', async () => {
    const scoped = await doc(['Scoped only']);
    await freshStore();
    idb.set('void-state::user:abc', scoped);

    await useApp.getState().load();

    expect(useApp.getState().state.games.map((game) => game.name)).toEqual(['Scoped only']);
    // Adopted, then cleared — the document now lives under the current key.
    expect(idb.has('void-state::user:abc')).toBe(false);
    expect(hasStoredDocument()).toBe(true);
  });

  it('picks the fullest document and never destroys the ones it passes over', async () => {
    const small = await doc(['One']);
    const big = await doc(['One', 'Two', 'Three']);
    await freshStore();
    idb.set('void-state::user:small', small);
    idb.set('void-state::user:big', big);

    await useApp.getState().load();

    expect(useApp.getState().state.games).toHaveLength(3);
    // The unchosen identity keeps its only copy rather than being deleted.
    expect(idb.has('void-state::user:small')).toBe(true);
  });

  it('prefers an unscoped document over any scoped one', async () => {
    const bare = await doc(['Bare']);
    const big = await doc(['One', 'Two', 'Three', 'Four']);
    await freshStore();
    idb.set('void-state', bare);
    idb.set('void-state::user:big', big);

    await useApp.getState().load();

    expect(useApp.getState().state.games.map((game) => game.name)).toEqual(['Bare']);
  });

  it('clearing local data removes scoped documents too', async () => {
    const first = await doc(['Scoped']);
    const other = await doc(['Another']);
    await freshStore();
    idb.set('void-state::user:abc', first);
    await useApp.getState().load();
    idb.set('void-state::user:other', other);

    await useApp.getState().clearLocalData();

    expect([...idb.keys()].filter((key) => key.startsWith('void-state'))).toEqual([]);
    expect(hasStoredDocument()).toBe(false);
  });

  it('does not adopt a cached legacy document after Clear finishes', async () => {
    const old = await doc(['Legacy game']);
    await freshStore();
    idb.set('void-state', old);
    let mainReads = 0;
    let release!: () => void;
    let started!: () => void;
    const reading = new Promise<void>((resolve) => {
      started = resolve;
    });
    vi.mocked(idbGet).mockImplementation(async (key) => {
      const value = idb.get(String(key));
      if (key === IDB_KEY && ++mainReads === 2) {
        started();
        await new Promise<void>((resolve) => {
          release = resolve;
        });
      }
      return value;
    });
    vi.mocked(idbSet).mockClear();
    try {
      const first = useApp.getState().load();
      const second = useApp.getState().load();
      await reading;
      await useApp.getState().clearLocalData();
      release();
      await Promise.all([first, second]);
      await flushPersist();
      expect(useApp.getState().state.games).toEqual([]);
      expect(hasStoredDocument()).toBe(false);
      expect(idb.has('void-state')).toBe(false);
      expect(idbSet).not.toHaveBeenCalled();
    } finally {
      vi.mocked(idbGet).mockImplementation(async (key) => idb.get(String(key)));
    }
  });

  it.each([false, true])(
    'waits for a started legacy write before Clear, including failed writes (%s)',
    async (failWrite) => {
      const old = await doc(['Legacy game']);
      await freshStore();
      idb.set('void-state::user:old', old);
      let release!: () => void;
      let started!: () => void;
      const writing = new Promise<void>((resolve) => {
        started = resolve;
      });
      const heldWrite = new Promise<void>((resolve) => {
        release = resolve;
      });
      vi.mocked(idbSet).mockClear();
      vi.mocked(idbSet).mockImplementationOnce(async (key, value) => {
        started();
        await heldWrite;
        if (failWrite) throw new Error('Migration write failed');
        idb.set(String(key), value);
      });
      const first = useApp.getState().load();
      const second = useApp.getState().load();
      await writing;
      let finished = false;
      const clear = useApp
        .getState()
        .clearLocalData()
        .then(() => {
          finished = true;
        });
      const duringClear = useApp.getState().load();
      await Promise.resolve();
      expect(finished).toBe(false);
      release();
      await Promise.all([first, second, clear, duringClear]);
      await flushPersist();
      expect(useApp.getState().loadError).toBe('');
      expect(useApp.getState().state.games).toEqual([]);
      expect(hasStoredDocument()).toBe(false);
      expect(idb.has('void-state::user:old')).toBe(false);
      expect(idbSet).toHaveBeenCalledTimes(1);
    },
  );
});

describe('addMissingPresetTasksEverywhere', () => {
  it.each(['single', 'all'] as const)(
    'preserves preset fields and owner edits when catching up %s accounts',
    (scope) => {
      const preset = PRESETS.find((item) => item.key === 'genshin')!;
      const gameId = useApp.getState().addGameFromPreset(preset, {});
      const original = useApp.getState().state;
      const [removed, renamed, ...missing] = original.tasks;
      const kept = [
        { ...removed!, deleted: true, sort: 40 },
        { ...renamed!, name: 'My routine', sort: 41 },
      ];
      useApp.getState().replaceState({ ...original, tasks: kept });

      const addMissing = () =>
        scope === 'single'
          ? useApp.getState().addMissingPresetTasks(gameId)
          : useApp.getState().addMissingPresetTasksEverywhere();
      expect(addMissing()).toBe(missing.length);
      const tasks = useApp.getState().state.tasks;
      expect(tasks.slice(0, 2)).toEqual(kept);
      expect(tasks.slice(2)).toEqual(
        missing.map((task, index) => ({
          ...task,
          id: expect.any(String),
          hlc: expect.objectContaining({ device: task.deviceId }),
          anchorAt: Date.now(),
          updatedAt: Date.now(),
          sort: 42 + index,
        })),
      );
      expect(new Set(tasks.map((task) => task.id)).size).toBe(tasks.length);
      const settled = useApp.getState().state;
      expect(addMissing()).toBe(0);
      expect(useApp.getState().state).toBe(settled);
    },
  );

  it('catches up two renamed accounts created from the same preset', () => {
    const genshin = PRESETS.find((preset) => preset.key === 'genshin')!;
    const euId = useApp.getState().addGameFromPreset(genshin, {});
    const naId = useApp.getState().addGameFromPreset(genshin, {});

    useApp.getState().updateGame(euId, { name: 'Europe account', short: 'GI-EU', accountLabel: 'Main EU' });
    useApp.getState().updateGame(naId, { name: 'America account', short: 'GI-NA', accountLabel: 'Alt NA' });

    const created = useApp.getState().state;
    expect(created.games.filter((game) => game.id === euId || game.id === naId)).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ id: euId, presetKey: 'genshin', short: 'GI-EU', accountLabel: 'Main EU' }),
        expect.objectContaining({ id: naId, presetKey: 'genshin', short: 'GI-NA', accountLabel: 'Alt NA' }),
      ]),
    );

    useApp.getState().replaceState({
      ...created,
      tasks: created.tasks.filter((task) => task.gameId !== euId && task.gameId !== naId),
    });

    expect(useApp.getState().addMissingPresetTasksEverywhere()).toBe(genshin.tasks.length * 2);
    for (const gameId of [euId, naId]) {
      expect(
        useApp
          .getState()
          .state.tasks.filter((task) => task.gameId === gameId)
          .map((task) => task.name),
      ).toEqual(genshin.tasks.map((task) => task.name));
    }
  });
});

describe('regen snapshot seeding', () => {
  it('creates one zero snapshot for each regen resource in a new preset game', () => {
    const preset = PRESETS.find((item) => item.key === 'genshin')!;
    const gameId = useApp.getState().addGameFromPreset(preset, {});
    const resources = useApp.getState().state.resources.filter((resource) => resource.gameId === gameId);
    const snapshots = useApp
      .getState()
      .state.snapshots.filter((snapshot) => resources.some((resource) => resource.id === snapshot.resourceId));
    const regenResources = resources.filter((resource) => resource.kind === 'regen');

    expect(snapshots).toHaveLength(regenResources.length);
    for (const resource of regenResources) {
      expect(snapshots.filter((snapshot) => snapshot.resourceId === resource.id)).toEqual([
        expect.objectContaining({ value: 0 }),
      ]);
    }
  });

  it('starts weekly stock full while leaving counters unmeasured', () => {
    const genshin = PRESETS.find((item) => item.key === 'genshin')!;
    const nte = PRESETS.find((item) => item.key === 'nte')!;
    const gameIds = [useApp.getState().addGameFromPreset(genshin, {}), useApp.getState().addGameFromPreset(nte, {})];
    const state = useApp.getState().state;
    const manualResources = state.resources.filter(
      (resource) => gameIds.includes(resource.gameId) && (resource.kind === 'counter' || resource.kind === 'weekly'),
    );

    expect(manualResources.map((resource) => resource.kind)).toEqual(expect.arrayContaining(['counter', 'weekly']));
    for (const resource of manualResources) {
      const snapshot = state.snapshots.find((snapshot) => snapshot.resourceId === resource.id);
      if (resource.kind === 'weekly') expect(snapshot?.value).toBe(resource.cap);
      else expect(snapshot).toBeUndefined();
    }
  });

  it('preserves a reduced City Stamina reading after a reload', async () => {
    const gameId = useApp.getState().addGameFromPreset(
      PRESETS.find((preset) => preset.key === 'nte')!,
      {},
    );
    const resource = useApp.getState().state.resources.find((res) => res.gameId === gameId && res.kind === 'weekly')!;
    useApp.getState().setEnergy(resource.id, 27);
    await flushPersist();
    await useApp.getState().load();
    const snapshot = latestSnapshots(useApp.getState().state.snapshots).get(resource.id);
    expect(snapshot?.value).toBe(27);
  });

  it('seeds a regen resource when it is added', () => {
    const gameId = useApp.getState().addBlankGame('Custom');
    useApp.getState().upsertResource({ gameId, name: 'Second energy', cap: 50, regenMinutes: 4 });
    const state = useApp.getState().state;
    const resource = state.resources.find((item) => item.gameId === gameId && item.name === 'Second energy')!;

    expect(state.snapshots.filter((snapshot) => snapshot.resourceId === resource.id)).toEqual([
      expect.objectContaining({ value: 0 }),
    ]);
  });
});

describe('resource rule edits', () => {
  it.each([{ regenMinutes: 5 }, { kind: 'counter' as const }])('keeps earned energy when changing %j', (patch) => {
    const { gameId, resourceId } = addGameWithResource(100, 10);
    writeEnergy(resourceId, 10);
    vi.advanceTimersByTime(60 * 60_000);
    useApp.getState().upsertResource({ id: resourceId, gameId, ...patch });

    const state = useApp.getState().state;
    const resource = state.resources.find((row) => row.id === resourceId)!;
    const snapshot = latestSnapshots(state.snapshots).get(resourceId)!;
    expect(projectEnergy(resource, snapshot, Date.now()).value).toBe(16);
    vi.advanceTimersByTime(10 * 60_000);
    expect(projectEnergy(resource, snapshot, Date.now()).value).toBe(patch.kind === 'counter' ? 16 : 18);
  });

  it('does not award energy or reserve for time spent at the previous cap', () => {
    const { gameId, resourceId } = addGameWithResource(100, 10, 10);
    writeEnergy(resourceId, 100, 10);
    vi.advanceTimersByTime(120 * 60_000);
    useApp.getState().upsertResource({ id: resourceId, gameId, cap: 200, reserveCap: 100 });

    const state = useApp.getState().state;
    const resource = state.resources.find((row) => row.id === resourceId)!;
    const snapshot = latestSnapshots(state.snapshots).get(resourceId)!;
    expect(projectEnergy(resource, snapshot, Date.now())).toMatchObject({ value: 100, reserve: 10 });
  });

  it('preserves over-cap readings when editing a cap and does not record presentation edits', () => {
    const { gameId, resourceId } = addGameWithResource(100, 10);
    writeEnergy(resourceId, 50);
    const before = useApp.getState().state.snapshots;
    useApp.getState().upsertResource({ id: resourceId, gameId, name: 'Renamed', sort: 2 });
    expect(useApp.getState().state.snapshots).toBe(before);
    useApp.getState().upsertResource({ id: resourceId, gameId, cap: 20 });
    useApp.getState().upsertResource({ id: resourceId, gameId, cap: 200 });
    const state = useApp.getState().state;
    const resource = state.resources.find((row) => row.id === resourceId)!;
    expect(projectEnergy(resource, latestSnapshots(state.snapshots).get(resourceId), Date.now()).value).toBe(50);
  });

  it('keeps already-held reserve while a cap edit passes through a smaller number', () => {
    const { gameId, resourceId } = addGameWithResource(100, 10, 100);
    writeEnergy(resourceId, 100, 50);
    useApp.getState().upsertResource({ id: resourceId, gameId, reserveCap: 2 });
    useApp.getState().upsertResource({ id: resourceId, gameId, reserveCap: 200 });
    const state = useApp.getState().state;
    const resource = state.resources.find((row) => row.id === resourceId)!;
    expect(projectEnergy(resource, latestSnapshots(state.snapshots).get(resourceId), Date.now()).reserve).toBe(50);
  });
});

describe('setEnergy', () => {
  it('keeps the reserve when only the main number is entered', () => {
    const { resourceId } = addGameWithResource(240, 6, 2400);
    writeEnergy(resourceId, 100, 800);
    writeEnergy(resourceId, 120);
    const latest = latestSnapshots(useApp.getState().state.snapshots).get(resourceId);
    expect(latest?.value).toBe(120);
    expect(latest?.reserve).toBe(800);
  });

  it('clamps to the resource cap and to zero', () => {
    const { resourceId } = addGameWithResource(100);

    writeEnergy(resourceId, 500);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(100);

    writeEnergy(resourceId, -20);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(0);
  });

  it('keeps only the newest snapshots per resource and always retains the latest write', () => {
    const { resourceId } = addGameWithResource(500);

    // Comfortably past the 200-per-resource retention limit.
    for (let index = 0; index < 260; index++) writeEnergy(resourceId, index);

    const mine = useApp.getState().state.snapshots.filter((s) => s.resourceId === resourceId);
    expect(mine.length).toBeLessThanOrEqual(200);
    // The most recent value survives trimming — that is what every projection reads.
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(259);
  });

  it('trims only the target resource, never a sibling', () => {
    const { gameId, resourceId } = addGameWithResource(500);
    useApp.getState().upsertResource({ gameId, name: 'Second', cap: 50, regenMinutes: 4 });
    const other = useApp.getState().state.resources.find((r) => r.name === 'Second' && !r.deleted)!;

    writeEnergy(other.id, 7);
    for (let index = 0; index < 250; index++) writeEnergy(resourceId, index);

    const siblings = useApp.getState().state.snapshots.filter((s) => s.resourceId === other.id);
    expect(siblings).toHaveLength(2);
    expect(latestSnapshots(siblings).get(other.id)?.value).toBe(7);
  });
});

describe('same-millisecond readings', () => {
  it('keeps the newest reading when two writes land in one millisecond', () => {
    const source = useApp.getState();
    source.addBlankGame('Race');
    const resource = useApp.getState().state.resources[0]!;

    // Date.now has millisecond resolution, so two quick writes — or a seeded zero
    // followed immediately by a typed value — share a timestamp. latestSnapshots
    // then breaks the tie on uuid order, which is a coin flip. The newest write
    // must win every time, not most of the time.
    const fixed = vi.spyOn(Date, 'now').mockReturnValue(1_700_000_000_000);
    try {
      useApp.getState().setEnergy(resource.id, 10);
      useApp.getState().setEnergy(resource.id, 84);
    } finally {
      fixed.mockRestore();
    }

    expect(latestSnapshots(useApp.getState().state.snapshots).get(resource.id)?.value).toBe(84);
  });
});

describe('adjustEnergy', () => {
  it('preserves the PROJECTED reserve rather than rolling it back to the snapshot', () => {
    // Regression guard for the load-bearing comment in store.ts: reserve keeps
    // accruing while the main bar sits at cap, and a quick +/- must not undo it.
    const { gameId, resourceId } = addGameWithResource(100, 8, 200);

    // Seed a snapshot well in the past so the reserve has had time to accrue.
    writeEnergy(resourceId, 100, 10);
    const seeded = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    const agedAt = seeded.takenAt - 6 * 60 * 60 * 1000;
    useApp.getState().replaceState({
      ...useApp.getState().state,
      snapshots: useApp.getState().state.snapshots.map((s) => (s.id === seeded.id ? { ...s, takenAt: agedAt } : s)),
    });

    const state = useApp.getState().state;
    const resource = state.resources.find((r) => r.id === resourceId)!;
    const game = state.games.find((g) => g.id === gameId);
    const aged = latestSnapshots(state.snapshots).get(resourceId)!;
    const projected = projectEnergy(resource, aged, Date.now(), game);

    vi.advanceTimersByTime(1_000);
    useApp.getState().adjustEnergy(resourceId, -10);

    const after = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    // The written reserve is the PROJECTED one, not the (stale) snapshot value.
    expect(after.reserve).toBe(projected.reserve ?? aged.reserve);
    expect(after.reserve ?? 0).toBeGreaterThanOrEqual(aged.reserve ?? 0);
  });

  it('applies the delta to the projected value and clamps at the cap', () => {
    const { resourceId } = addGameWithResource(100);
    writeEnergy(resourceId, 95);

    vi.advanceTimersByTime(1_000);
    useApp.getState().adjustEnergy(resourceId, 20);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(100);

    vi.advanceTimersByTime(1_000);
    useApp.getState().adjustEnergy(resourceId, -1000);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(0);
  });

  it('does nothing for an unknown resource', () => {
    const before = useApp.getState().state.snapshots.length;
    useApp.getState().adjustEnergy('missing-resource', 5);
    expect(useApp.getState().state.snapshots).toHaveLength(before);
  });

  it('preserves fractional regeneration phase when adjusting a partial bar', () => {
    const { resourceId } = addGameWithResource(100, 8, 0);
    writeEnergy(resourceId, 50);
    vi.advanceTimersByTime(14 * 60_000); // +1 full point (51) and 6m into the next (2m from 52)
    useApp.getState().adjustEnergy(resourceId, -10);
    const snap1 = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    expect(snap1.value).toBe(41);
    vi.advanceTimersByTime(2 * 60_000);
    const s1 = useApp.getState().state;
    const res = s1.resources.find((r) => r.id === resourceId)!;
    const game = s1.games.find((g) => g.id === res.gameId);
    expect(projectEnergy(res, snap1, Date.now(), game).value).toBe(42);

    vi.advanceTimersByTime(10_000);
    useApp.getState().adjustEnergy(resourceId, -5);
    const snap2 = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    expect(snap2.value).toBe(37);
    expect(snap2.takenAt).toBeGreaterThan(snap1.takenAt);
  });

  it('does not backdate takenAt when spending from a full bar', () => {
    const { resourceId } = addGameWithResource(100, 8, 0);
    writeEnergy(resourceId, 100);
    vi.advanceTimersByTime(6 * 60_000);
    const before = Date.now();
    useApp.getState().adjustEnergy(resourceId, -20);
    const snap = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    expect(snap.value).toBe(80);
    expect(snap.takenAt).toBe(before);
  });
});

describe('setTaskCount', () => {
  it('marks done only once the count reaches the effective target', () => {
    const store = useApp.getState();
    const gameId = store.addBlankGame('Counted');
    store.addTask(gameId, 'Weekly Bosses', 'weekly');
    const task = useApp.getState().state.tasks.find((t) => t.gameId === gameId)!;
    const target = effectiveCountTarget(task);

    useApp.getState().setTaskCount(task.id, '2026-W30', target - 1);
    let row = useApp.getState().state.completions.find((c) => c.taskId === task.id)!;
    expect(row.countDone).toBe(target - 1);
    expect(row.done).toBe(false);

    useApp.getState().setTaskCount(task.id, '2026-W30', target);
    row = useApp.getState().state.completions.find((c) => c.taskId === task.id)!;
    expect(row.done).toBe(true);
  });

  it('keeps separate period keys independent', () => {
    const store = useApp.getState();
    const gameId = store.addBlankGame('Counted');
    store.addTask(gameId, 'Weekly Bosses', 'weekly');
    const task = useApp.getState().state.tasks.find((t) => t.gameId === gameId)!;

    useApp.getState().setTaskCount(task.id, '2026-W30', 1);
    useApp.getState().setTaskCount(task.id, '2026-W31', 3);

    const rows = useApp.getState().state.completions.filter((c) => c.taskId === task.id);
    expect(rows).toHaveLength(2);
    expect(rows.find((r) => r.periodKey === '2026-W30')?.countDone).toBe(1);
    expect(rows.find((r) => r.periodKey === '2026-W31')?.countDone).toBe(3);
  });
});

describe('task timers', () => {
  it('clamps a stepped timer at now', () => {
    const now = 1_700_000_000_000;
    vi.setSystemTime(now);
    const store = useApp.getState();
    const gameId = store.addBlankGame('Timers');
    store.addTask(gameId, 'Crystalfly Trap (Crystal Cores)', 'custom', 7);
    const task = useApp.getState().state.tasks.find((item) => item.gameId === gameId)!;
    store.updateTask(task.id, {
      mode: 'timer',
      timerDurationMinutes: 10_080,
      timerStepMinutes: 720,
      timerEndsAt: now + 60 * 60_000,
    });

    useApp.getState().advanceTaskTimer(task.id, 'cycle', 720);

    expect(useApp.getState().state.tasks.find((item) => item.id === task.id)?.timerEndsAt).toBe(now);
  });

  it('restarts a running timer without a step', () => {
    const now = 1_700_000_000_000;
    vi.setSystemTime(now);
    const store = useApp.getState();
    const gameId = store.addBlankGame('Timers');
    store.addTask(gameId, 'Expedition', 'daily');
    const task = useApp.getState().state.tasks.find((item) => item.gameId === gameId)!;
    store.updateTask(task.id, {
      mode: 'timer',
      timerDurationMinutes: 120,
      timerStepMinutes: undefined,
      timerEndsAt: now + 30 * 60_000,
    });
    vi.advanceTimersByTime(10 * 60_000);

    useApp.getState().advanceTaskTimer(task.id, 'day', 15);

    expect(useApp.getState().state.tasks.find((item) => item.id === task.id)?.timerEndsAt).toBe(
      Date.now() + 120 * 60_000,
    );
  });
});

describe('deleteGame', () => {
  it('tombstones the game and every child row instead of hard-deleting them', () => {
    // Hard deletes would be resurrected by the LWW merge on the next sync.
    const store = useApp.getState();
    const gameId = store.addBlankGame('Doomed');
    store.upsertResource({ gameId, name: 'Energy', cap: 10 });
    store.addTask(gameId, 'Daily', 'daily');
    store.upsertChip({ gameId, label: 'Domain', delta: -20 });
    store.upsertEvent({ gameId, name: 'Banner', start: Date.now(), end: Date.now() + 1000 });
    store.addReminder('Game reminder', Date.now() + 1000, gameId);
    store.upsertRule({ gameId, type: 'event_end', enabled: true });
    const otherGameId = store.addBlankGame('Keep');
    store.addReminder('Other game reminder', Date.now() + 1000, otherGameId);
    store.addReminder('Global reminder', Date.now() + 1000, null);
    store.upsertRule({ gameId: otherGameId, type: 'event_end', enabled: true });
    store.upsertRule({ gameId: null, type: 'event_end', enabled: true });

    useApp.getState().deleteGame(gameId);
    const after = useApp.getState().state;

    expect(after.games.find((g) => g.id === gameId)?.deleted).toBe(true);
    for (const collection of [
      after.resources,
      after.tasks,
      after.chips,
      after.events,
      after.reminders,
      after.alertRules,
    ]) {
      const children = collection.filter((row) => (row as { gameId?: string }).gameId === gameId);
      expect(children.length).toBeGreaterThan(0);
      expect(children.every((row) => (row as { deleted?: boolean }).deleted === true)).toBe(true);
    }
    expect(after.reminders.filter((row) => !row.deleted).map((row) => row.message)).toEqual([
      'Other game reminder',
      'Global reminder',
    ]);
    expect(after.alertRules.filter((row) => !row.deleted).map((row) => row.gameId)).toEqual([otherGameId, null]);
  });
});

describe('updateSettings', () => {
  it('keeps the other device first edit when each device changes a different setting', () => {
    const original = emptyState();
    original.settings.localTz = 'UTC';
    useApp.setState({ state: original });
    useApp.getState().updateSettings({ localTz: 'Europe/Warsaw' });
    const phone = useApp.getState().state;

    useApp.setState({ state: original });
    vi.advanceTimersByTime(1000);
    useApp.getState().updateSettings({ sleepHours: 10 });
    const desktop = useApp.getState().state;

    for (const merged of [mergeState(phone, desktop), mergeState(desktop, phone)]) {
      expect(merged.settings.localTz).toBe('Europe/Warsaw');
      expect(merged.settings.sleepHours).toBe(10);
    }
  });

  it('advances the clock only for the fields actually touched', () => {
    useApp.getState().updateSettings({ sleepHours: 8, localTz: 'Europe/Warsaw' });
    const first = useApp.getState().state.settings;
    const untouchedClock = first.fieldUpdatedAt?.localTz;

    useApp.getState().updateSettings({ sleepHours: 9 });
    const second = useApp.getState().state.settings;

    expect(second.sleepHours).toBe(9);
    expect(second.localTz).toBe('Europe/Warsaw');
    expect(second.fieldUpdatedAt?.localTz).toBe(untouchedClock);
    expect(second.fieldUpdatedAt?.sleepHours ?? 0).toBeGreaterThanOrEqual(first.fieldUpdatedAt?.sleepHours ?? 0);
  });
});

describe('upsertEvents', () => {
  it('keeps the completion choice when saving an event as a new copy', () => {
    const gameId = useApp.getState().addBlankGame('Events');
    useApp.getState().upsertEvent({ id: 'original', gameId, name: 'Completed event', done: true });
    const original = useApp.getState().state.events.find((event) => event.id === 'original')!;
    expect(original.done).toBe(true);
    useApp.getState().deleteEvent(original.id);
    useApp.getState().upsertEvent({ gameId, name: original.name, done: original.done });
    const events = useApp.getState().state.events;
    expect(events.find((event) => event.id === original.id)?.deleted).toBe(true);
    expect(events.filter((event) => !event.deleted)).toEqual([
      expect.objectContaining({ name: original.name, done: true }),
    ]);
  });

  it('appends in order and updates existing ids in place rather than duplicating', () => {
    const store = useApp.getState();
    const gameId = store.addBlankGame('Batch');
    const start = Date.now();

    useApp.getState().upsertEvents([
      { gameId, name: 'First', start, end: start + 1000 },
      { gameId, name: 'Second', start, end: start + 2000 },
      { gameId, name: 'Third', start, end: start + 3000 },
    ]);

    const live = () => useApp.getState().state.events.filter((e) => !e.deleted);
    expect(live().map((e) => e.name)).toEqual(['First', 'Second', 'Third']);

    const second = live().find((e) => e.name === 'Second')!;
    useApp.getState().upsertEvents([
      { id: second.id, gameId, name: 'Second (renamed)' },
      { gameId, name: 'Fourth', start, end: start + 4000 },
    ]);

    expect(live()).toHaveLength(4);
    expect(live().map((e) => e.name)).toEqual(['First', 'Second (renamed)', 'Third', 'Fourth']);
  });

  it('is a single commit — one batch produces one new state object', () => {
    const store = useApp.getState();
    const gameId = store.addBlankGame('Batch');
    const start = Date.now();
    const seen: unknown[] = [];
    const unsubscribe = useApp.subscribe((s) => {
      if (!seen.includes(s.state)) seen.push(s.state);
    });

    seen.length = 0;
    useApp
      .getState()
      .upsertEvents(
        Array.from({ length: 25 }, (_, index) => ({ gameId, name: `Event ${index}`, start, end: start + index })),
      );
    unsubscribe();

    expect(seen).toHaveLength(1);
  });
});

describe('importJson', () => {
  it('does not promote an impossible backup reading over the current local reading', () => {
    const { resourceId } = addGameWithResource();
    writeEnergy(resourceId, 27);
    const before = latestSnapshots(useApp.getState().state.snapshots).get(resourceId)!;
    vi.advanceTimersByTime(1000);
    const incoming = emptyState();
    incoming.snapshots = [{ id: 'future-backup-reading', resourceId, value: 99, takenAt: Date.now() + 86_400_000 }];

    expect(useApp.getState().importJson(JSON.stringify(incoming))).toBe(true);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)).toEqual(before);
    expect(useApp.getState().state.snapshots.some((snapshot) => snapshot.id === 'future-backup-reading')).toBe(false);
  });

  it('returns false for text that is not JSON at all', () => {
    expect(useApp.getState().importJson('not json at all')).toBe(false);
  });

  it('rejects garbage outright, and leaves existing data intact', () => {
    // This used to return true and merge an empty state — a silent no-op that
    // told the user their broken backup had imported fine. Import is the one
    // place with a human standing there who can be told the file is bad, so it
    // now schema-validates and refuses. The non-destructive half of the old
    // contract still holds: their existing games survive.
    useApp.getState().addBlankGame('Keep me');
    const before = useApp.getState().state;

    expect(useApp.getState().importJson(JSON.stringify({ nope: true }))).toBe(false);
    expect(useApp.getState().state).toBe(before);

    const invalid = emptyState();
    invalid.games = [{ ...before.games[0]!, monthlyResetDay: 31 }];
    expect(useApp.getState().importJson(JSON.stringify(invalid))).toBe(false);
    expect(useApp.getState().state).toBe(before);
  });

  it('imports a BARE state — not an export envelope', () => {
    // Settings.tsx unwraps `{ state }` before calling in; the store action itself
    // takes the state directly. Passing an envelope silently imports nothing.
    const incoming = emptyState();
    const gameId = useApp.getState().addBlankGame('Source');
    const source = useApp.getState().state.games.find((g) => g.id === gameId)!;
    incoming.games = [{ ...source, id: 'imported-game', name: 'Imported' }];

    // An envelope is now an explicit failure rather than a silent no-op, which
    // is the difference between "nothing happened" and "we told you why".
    expect(useApp.getState().importJson(JSON.stringify({ state: incoming }))).toBe(false);
    expect(useApp.getState().state.games.some((g) => g.id === 'imported-game')).toBe(false);

    expect(useApp.getState().importJson(JSON.stringify(incoming))).toBe(true);
    expect(useApp.getState().state.games.some((g) => g.id === 'imported-game')).toBe(true);
  });
});

describe('per-game tracking customization', () => {
  it('reorders resources in one game without changing snapshots or another account', () => {
    const { gameId, resourceId } = addGameWithResource();
    const otherGameId = useApp.getState().addBlankGame('Other account');
    useApp.getState().upsertResource({ gameId, name: 'Second resource', sort: 0 });
    const before = useApp.getState().state;
    const second = before.resources.find((item) => item.gameId === gameId && item.id !== resourceId)!;
    const other = before.resources.filter((item) => item.gameId === otherGameId);
    useApp.getState().moveResource(second.id, -1);
    const after = useApp.getState().state;
    expect(
      after.resources
        .filter((item) => item.gameId === gameId)
        .sort((a, b) => a.sort - b.sort)
        .map((item) => item.id),
    ).toEqual([second.id, resourceId]);
    expect(after.resources.filter((item) => item.gameId === otherGameId)).toEqual(other);
    expect(after.snapshots).toEqual(before.snapshots);
  });

  it('edits a reminder without moving it between games or reviving a deleted reminder', () => {
    const { gameId } = addGameWithResource();
    useApp.getState().addReminder('Original', Date.now(), gameId);
    const reminder = useApp.getState().state.reminders[0]!;
    useApp.getState().updateReminder(reminder.id, { message: '  Updated  ', at: reminder.at + 1000 });
    expect(useApp.getState().state.reminders[0]).toMatchObject({
      id: reminder.id,
      gameId,
      message: 'Updated',
      at: reminder.at + 1000,
    });
    useApp.getState().deleteReminder(reminder.id);
    const deleted = useApp.getState().state.reminders[0];
    useApp.getState().updateReminder(reminder.id, { message: 'Stale edit', at: reminder.at });
    expect(useApp.getState().state.reminders[0]).toEqual(deleted);
  });
});

describe('Wave 1 storage, preset anchors, compaction and cross-tab sync', () => {
  it('migrates embedded localHistory out of memoria-state into memoria-history and clears both', async () => {
    useApp.getState().addBlankGame('Legacy owner');
    await flushPersist();
    const state = useApp.getState().state;
    const legacyHistory = { ...emptyHistory('legacy'), journal: useApp.getState().history.journal };
    putSingleKeyDocument({ ...state, localHistory: legacyHistory });
    idb.delete('memoria-history');

    await useApp.getState().load();
    await flushPersist();

    expect((storedDocument(idb) as Record<string, unknown>).localHistory).toBeUndefined();
    expect((idb.get('memoria-history') as { journal: unknown[] }).journal.length).toBeGreaterThan(0);

    await useApp.getState().clearLocalData();
    expect(hasStoredDocument()).toBe(false);
    expect(idb.has('memoria-history')).toBe(false);
  });

  it('anchors nte-tycoon-fund to 2026-11-09T04:00:00Z on addGameFromPreset', () => {
    const nte = PRESETS.find((p) => p.key === 'nte')!;
    const gameId = useApp.getState().addGameFromPreset(nte, {});
    const fund = useApp
      .getState()
      .state.tasks.find((t) => t.gameId === gameId && t.presetTaskKey === 'nte-tycoon-fund')!;
    expect(fund.anchorAt).toBe(Date.UTC(2026, 10, 9, 4));
  });

  it('compacts tombstones older than retention while keeping recent tombstones on load', async () => {
    useApp.getState().addBlankGame('Active');
    await flushPersist();
    const t = Date.now();
    const baseGame = useApp.getState().state.games[0]!;
    const agedTombstone = {
      ...baseGame,
      id: 'old-tombstone',
      deleted: true,
      updatedAt: t - TOMBSTONE_RETENTION_MS - 1_000,
    };
    const recentTombstone = {
      ...baseGame,
      id: 'recent-tombstone',
      deleted: true,
      updatedAt: t - 10_000,
    };
    putSingleKeyDocument({
      ...useApp.getState().state,
      games: [baseGame, agedTombstone, recentTombstone],
    });

    await useApp.getState().load();
    const ids = useApp.getState().state.games.map((g) => g.id);
    expect(ids).toContain('recent-tombstone');
    expect(ids).not.toContain('old-tombstone');
  });

  it('slims a tombstone past 90 days on load, writes it once, and leaves it alone after', async () => {
    useApp.getState().addBlankGame('Active');
    await flushPersist();
    const deletedAt = Date.now() - 100 * 86_400_000;
    const baseGame = useApp.getState().state.games[0]!;
    const aged = {
      ...baseGame,
      id: 'aged-tombstone',
      deleted: true,
      titleFont: 'Serif',
      image: 'data:image/png;base64,iVBORw0KGgo=',
      updatedAt: deletedAt,
      hlc: { wall: deletedAt, counter: 0, device: 'other-phone' },
    };
    putSingleKeyDocument({ ...useApp.getState().state, games: [baseGame, aged] });

    await useApp.getState().load();
    await flushPersist();
    const saved = (storedDocument(idb) as { games: Record<string, unknown>[] }).games.find(
      (game) => game.id === 'aged-tombstone',
    );
    expect(saved).toMatchObject({ deleted: true, name: baseGame.name, updatedAt: deletedAt, hlc: aged.hlc });
    expect(saved).not.toHaveProperty('image');
    expect(saved).not.toHaveProperty('titleFont');

    vi.mocked(idbSetMany).mockClear();
    await useApp.getState().load();
    await flushPersist();
    expect(idbSetMany).not.toHaveBeenCalled();
  });

  it('thins a reading log over the document limit instead of failing every save', async () => {
    const { resourceId } = addGameWithResource();
    writeEnergy(resourceId, 37);
    await flushPersist();
    // 150 other resources' worth of readings: valid data, past the 20,000-row limit.
    const bulk = Array.from({ length: 20_500 }, (_, i) => ({
      id: `bulk-${i}`,
      resourceId: `bulk-resource-${i % 150}`,
      value: 1,
      takenAt: 1_000 + i,
    }));
    useApp.getState().batch((state) => ({ ...state, snapshots: [...state.snapshots, ...bulk] }), 'Readings import');
    expect(useApp.getState().state.snapshots).toHaveLength(20_000);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(37);

    // A merged arrival that skipped the edit path is thinned on its way to disk.
    useApp.getState().replaceState({
      ...useApp.getState().state,
      snapshots: [
        ...useApp.getState().state.snapshots,
        ...bulk.map((s) => ({ ...s, id: `${s.id}-more`, takenAt: s.takenAt + 50_000 })),
      ],
    });
    await flushPersist();
    expect(useApp.getState().saveError).toBe('');
    const saved = storedDocument(idb) as { snapshots: { resourceId: string; value: number }[] };
    expect(saved.snapshots).toHaveLength(20_000);
    expect(safeParseAppState(saved).success).toBe(true);
    expect(latestSnapshots(saved.snapshots as never).get(resourceId)?.value).toBe(37);
  });

  it('merges cross-tab BroadcastChannel saved updates without re-broadcasting', async () => {
    vi.useRealTimers();
    const listener = vi.fn();
    const other = new BroadcastChannel('memoria-state');
    other.addEventListener('message', (event) => listener(event.data));
    try {
      const remoteGameId = useApp.getState().addBlankGame('Local copy');
      await flushPersist();
      await vi.waitFor(() => expect(listener).toHaveBeenCalledTimes(1));
      const updated = {
        ...useApp.getState().state,
        games: useApp
          .getState()
          .state.games.map((g) =>
            g.id === remoteGameId
              ? { ...g, name: 'Remote tab edit', hlc: { wall: Date.now() + 50_000, counter: 0, device: 'other-tab' } }
              : g,
          ),
      };
      putSlicedDocument(updated);
      listener.mockClear();
      other.postMessage({ type: 'saved', sender: 'other-tab' });

      await vi.waitFor(() => {
        expect(useApp.getState().state.games.find((g) => g.id === remoteGameId)?.name).toBe('Remote tab edit');
      });
      await flushPersist();
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(listener).not.toHaveBeenCalled();
    } finally {
      other.close();
      closeTabSyncForTest();
    }
  });
});

describe('sliced storage', () => {
  it('moves a single-key document into slices, then retires the single key', async () => {
    useApp.getState().addBlankGame('From before slices');
    await flushPersist();
    putSingleKeyDocument(storedDocument(idb));
    expect(idb.has('memoria-s:meta')).toBe(false);

    await useApp.getState().load();
    await flushPersist();

    expect(useApp.getState().state.games.map((game) => game.name)).toEqual(['From before slices']);
    expect(idb.has('memoria-s:meta')).toBe(true);
    expect(idb.has(IDB_KEY)).toBe(false);
    expect(storedDocument(idb).games.map((game: { name: string }) => game.name)).toEqual(['From before slices']);
  });

  it('keeps the single key when the sliced write fails, and retries', async () => {
    useApp.getState().addBlankGame('Kept');
    await flushPersist();
    putSingleKeyDocument(storedDocument(idb));
    vi.mocked(idbSetMany).mockRejectedValueOnce(new Error('disk full'));

    await useApp.getState().load();
    await expect(flushPersist()).rejects.toThrow('disk full');
    expect(idb.has(IDB_KEY)).toBe(true);

    useApp.getState().updateGame(useApp.getState().state.games[0]!.id, { name: 'Kept, then saved' });
    await flushPersist();
    expect(idb.has(IDB_KEY)).toBe(false);
    expect(storedDocument(idb).games[0].name).toBe('Kept, then saved');
  });

  it('adopts a pre-rename document straight into slices', async () => {
    useApp.getState().addBlankGame('Technogg game');
    await flushPersist();
    const old = storedDocument(idb);
    idb.clear();
    idb.set('technogg-state', old);

    await useApp.getState().load();
    await flushPersist();

    expect(useApp.getState().state.games.map((game) => game.name)).toEqual(['Technogg game']);
    expect(idb.has('technogg-state')).toBe(false);
    expect(idb.has(IDB_KEY)).toBe(false);
    expect(idb.has('memoria-s:meta')).toBe(true);
  });
});

describe('dispatchAction', () => {
  it('applies a shared action as one history entry and returns its undo', () => {
    const gameId = useApp.getState().addBlankGame('Marks');
    const undo = useApp
      .getState()
      .dispatchAction({ kind: 'track.mark', gameId, ref: 'archon-prologue', state: 'done' });
    expect(useApp.getState().state.questMarks.find((mark) => mark.questId === 'archon-prologue')?.state).toBe('done');
    expect(useApp.getState().history.journal.at(-1)?.label).toBe('Mark');
    expect(undo).toEqual({ kind: 'track.mark', gameId, ref: 'archon-prologue', state: null });
    useApp.getState().dispatchAction(undo!);
    const mark = useApp.getState().state.questMarks.find((item) => item.questId === 'archon-prologue');
    expect(mark?.deleted).toBe(true);
  });

  it('refuses an invalid action and changes nothing', () => {
    const before = useApp.getState().state;
    expect(useApp.getState().dispatchAction({ kind: 'energy.spend', resourceId: 'x', amount: -1, opId: 'a' })).toBe(
      undefined,
    );
    expect(useApp.getState().state).toBe(before);
  });

  it('keeps the store methods on the shared actions', () => {
    const { resourceId } = addGameWithResource(100, 8);
    writeEnergy(resourceId, 50);
    vi.advanceTimersByTime(1_000);
    useApp.getState().adjustEnergy(resourceId, -20);
    expect(latestSnapshots(useApp.getState().state.snapshots).get(resourceId)?.value).toBe(30);
    useApp
      .getState()
      .setQuestMarks(useApp.getState().state.games[0]!.id, [
        { questId: 'archon-prologue', partId: '1', state: 'partial' },
      ]);
    expect(useApp.getState().state.questMarks.at(-1)).toMatchObject({
      questId: 'archon-prologue',
      partId: '1',
      state: 'partial',
    });
  });
});

describe('Schema 14 writes', () => {
  it('saves event progress as the ev: mark eventStatus reads, keeping the row in step', async () => {
    const gameId = useApp.getState().addBlankGame('Genshin');
    useApp.getState().upsertEvent({ id: 'ev1', gameId, name: 'Hour of Ruin', sourceKey: 'genshin:21970' });
    useApp.getState().upsertEvent({ id: 'ev2', gameId, name: 'Hand-made' });
    const state = () => useApp.getState().state;
    const status = (id: string) =>
      eventStatus(
        state(),
        state().events.find((event) => event.id === id)!,
      );
    const mark = (questId: string) => state().questMarks.find((row) => row.id === `${gameId}|${questId}`);

    vi.advanceTimersByTime(1_000);
    useApp.getState().toggleEventDone('ev1');
    expect(mark('ev:genshin:21970')).toMatchObject({ state: 'done' });
    expect(status('ev1')).toBe('done');
    expect(state().events.find((event) => event.id === 'ev1')!.done).toBe(true);
    vi.advanceTimersByTime(1_000);
    useApp.getState().toggleEventDone('ev1');
    expect(mark('ev:genshin:21970')!.deleted).toBe(true);
    expect(status('ev1')).toBe('none');

    vi.advanceTimersByTime(1_000);
    useApp.getState().setEventPartsDone('ev2', 1);
    expect(mark('ev:id:ev2')).toMatchObject({ state: 'partial' });
    vi.advanceTimersByTime(1_000);
    useApp.getState().setEventPartsDone('ev2', 2);
    expect(mark('ev:id:ev2')).toMatchObject({ state: 'done' });
    expect(status('ev2')).toBe('done');
    vi.advanceTimersByTime(1_000);
    useApp.getState().setEventPartsDone('ev2', 0);
    expect(mark('ev:id:ev2')!.deleted).toBe(true);
    vi.advanceTimersByTime(1_000);
    useApp.getState().setEventProgress('ev2', 'partial');
    expect(status('ev2')).toBe('partial');
    expect(state().events.find((event) => event.id === 'ev2')!.partsDone).toBe(1);
  });

  it('keeps tree links on custom quests and notes', () => {
    const quest = useApp.getState().saveCustomQuest({
      gameId: 'g1',
      title: 'Chests',
      kind: 'side',
      parentRef: 'archon-ch7-act5|2',
      nodeKind: 'task',
      parentTitle: 'Like Melting Snow',
    });
    const note = useApp.getState().saveNote({ gameId: 'g1', body: 'East side', attachRef: 'ev:genshin:21970' });
    const state = useApp.getState().state;
    expect(state.customQuests.find((row) => row.id === quest)).toMatchObject({
      parentRef: 'archon-ch7-act5|2',
      nodeKind: 'task',
      parentTitle: 'Like Melting Snow',
    });
    expect(state.notes.find((row) => row.id === note)!.attachRef).toBe('ev:genshin:21970');
    expect(safeParseAppState(state).success).toBe(true);
  });

  it('writes achievement ticks to their own slice and undoes them out of order', async () => {
    const gameId = useApp.getState().addBlankGame('Genshin');
    await flushPersist();
    vi.mocked(idbSetMany).mockClear();
    vi.advanceTimersByTime(1_000);
    useApp.getState().dispatchAction({ kind: 'track.mark', gameId, ref: 'ach:a', state: 'done' });
    await flushPersist();
    expect(idbSetMany).toHaveBeenCalledWith([
      ['memoria-s:achievementLedgers', useApp.getState().state.achievementLedgers],
    ]);
    vi.advanceTimersByTime(1_000);
    useApp.getState().dispatchAction({ kind: 'track.mark', gameId, ref: 'ach:b', state: 'done' });
    const journal = useApp.getState().history.journal;
    const first = journal.find((entry) => entry.changes.some((change) => 'a' in ((change.after?.e as object) ?? {})))!;
    // The journal keeps the changed entry only, not the ledger.
    expect(Object.keys(first.changes[0]!.after!.e as object)).toEqual(['a']);
    vi.advanceTimersByTime(1_000);
    useApp.getState().undoActivity(first.id);
    const state = useApp.getState().state;
    expect(achievementState(state, gameId, 'a')).toBeNull();
    expect(achievementState(state, gameId, 'b')).toBe('done');
    expect(state.achievementLedgers[0]!.e.a![0]).toBe(0);
  });
});
