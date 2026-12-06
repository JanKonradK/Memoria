import { afterEach, describe, expect, it, vi } from 'vitest';
import { achievementLedgerId, achievementState } from '../src/achievements';
import { applyAction, eventStatus, type ActionContext } from '../src/actions';
import { emptyHistory, jsonBytes, recordAction, stampChanges, undoAction, type LocalHistory } from '../src/history';
import { stateClocks } from '../src/hlc';
import { mergeState, normalizeState } from '../src/merge';
import { migrateState } from '../src/migrations';
import { APP_STATE_COLLECTION_LIMITS, safeParseAppState } from '../src/validation';
import {
  CURRENT_SCHEMA_VERSION,
  MAX_ACHIEVEMENT_ENTRIES,
  type AchievementEntry,
  type AchievementLedger,
  type AppState,
} from '../src/types';
import { makeEvent, makeState } from './helpers';

afterEach(() => vi.useRealTimers());

const ctx = (over: Partial<ActionContext> = {}): ActionContext => ({
  via: 'ui',
  now: 1_000_000,
  makeId: () => 'id',
  device: 'phone',
  ...over,
});

function ledger(
  gameId: string,
  e: Record<string, AchievementEntry>,
  wall: number,
  device: string,
  over: Partial<AchievementLedger> = {},
): AchievementLedger {
  return {
    id: achievementLedgerId(gameId),
    gameId,
    e,
    updatedAt: wall,
    hlc: { wall, counter: 0, device },
    deviceId: device,
    ...over,
  };
}

const withLedgers = (achievementLedgers: AchievementLedger[]): AppState => makeState({ achievementLedgers });
const json = (value: unknown) => JSON.stringify(value);

describe('Schema 13 → 14 migration', () => {
  const clock = (wall: number, counter = 0, device = 'phone') => ({ wall, counter, device });
  function v13() {
    const state = makeState() as unknown as Record<string, unknown>;
    delete state.achievementLedgers;
    return {
      ...state,
      schemaVersion: 13,
      events: [
        makeEvent({ id: 'e1', sourceKey: 'genshin:21970', done: true, updatedAt: 70, hlc: clock(70, 3) }),
        makeEvent({ id: 'e2', partsDone: 2, parts: 3, updatedAt: 80, hlc: clock(80) }),
        makeEvent({ id: 'e3', sourceKey: 'genshin:1', done: true, updatedAt: 90, hlc: clock(90) }),
        makeEvent({ id: 'e4', sourceKey: 'genshin:2', done: true, updatedAt: 95, hlc: clock(95) }),
        makeEvent({ id: 'e5', done: true, deleted: true, updatedAt: 99, hlc: clock(99) }),
        makeEvent({ id: 'e6', partsDone: 0, updatedAt: 99, hlc: clock(99) }),
      ],
      questMarks: [
        // The player cleared e3 after ticking it: their later word stays.
        {
          id: 'g1|ev:genshin:1',
          gameId: 'g1',
          questId: 'ev:genshin:1',
          state: 'partial',
          deleted: true,
          updatedAt: 91,
          hlc: clock(91, 0, 'pc'),
        },
        // An older mark is replaced by the event row's newer progress.
        {
          id: 'g1|ev:genshin:2',
          gameId: 'g1',
          questId: 'ev:genshin:2',
          state: 'partial',
          updatedAt: 10,
          hlc: clock(10, 0, 'pc'),
        },
      ],
    };
  }

  it('turns event progress into ev: marks carrying the event row’s own clock', () => {
    const state = normalizeState(v13());
    expect(state.schemaVersion).toBe(CURRENT_SCHEMA_VERSION);
    expect(state.achievementLedgers).toEqual([]);
    expect(state.questMarks.map((mark) => [mark.id, mark.state, mark.deleted ?? false, mark.hlc])).toEqual([
      ['g1|ev:genshin:1', 'partial', true, clock(91, 0, 'pc')],
      ['g1|ev:genshin:2', 'done', false, clock(95)],
      ['g1|ev:genshin:21970', 'done', false, clock(70, 3)],
      ['g1|ev:id:e2', 'partial', false, clock(80)],
    ]);
    const events = new Map(state.events.map((event) => [event.id, event]));
    expect(eventStatus(state, events.get('e1')!)).toBe('done');
    expect(eventStatus(state, events.get('e2')!)).toBe('partial');
    expect(eventStatus(state, events.get('e3')!)).toBe('none');
  });

  it('is deterministic across device clocks and idempotent', () => {
    vi.useFakeTimers();
    vi.setSystemTime(Date.parse('2026-01-01T00:00:00Z'));
    const first = json(normalizeState(v13()));
    vi.setSystemTime(Date.parse('2031-07-15T12:34:56Z'));
    const second = json(normalizeState(v13()));
    expect(second).toBe(first);
    expect(json(normalizeState(JSON.parse(first)))).toBe(first);
    expect(json(migrateState(JSON.parse(first)))).toBe(first);
    // Two devices that migrated on their own merge into the same marks.
    const merged = mergeState(JSON.parse(first), JSON.parse(second));
    expect(json(merged.questMarks)).toBe(json(JSON.parse(first).questMarks));
  });
});

describe('achievement ledger validation', () => {
  it('accepts the new optional fields and the raised quest-mark cap', () => {
    const state = makeState({
      customQuests: [
        {
          id: 'c1',
          gameId: 'g1',
          title: 'Chests',
          kind: 'side',
          parentRef: 'archon-ch7-act5|2',
          nodeKind: 'task',
          parentTitle: 'Hour of Ruin',
          updatedAt: 1,
        },
      ],
      notes: [{ id: 'n1', gameId: 'g1', title: '', body: 'x', sort: 0, attachRef: 'ev:genshin:21970', updatedAt: 1 }],
      achievementLedgers: [ledger('g1', { '81001': [1, 5, 0, 'phone'] }, 5, 'phone')],
    });
    expect(safeParseAppState(state).success).toBe(true);
    expect(APP_STATE_COLLECTION_LIMITS.questMarks).toBe(80_000);
  });

  it('rejects a ledger named for another game, a bad entry, or too many entries', () => {
    const bad = (row: unknown) => safeParseAppState({ ...makeState(), achievementLedgers: [row] }).success;
    expect(bad({ ...ledger('g1', {}, 1, 'p'), id: 'ach:g2' })).toBe(false);
    expect(bad(ledger('g1', { a: [4, 1, 0, 'p'] as unknown as AchievementEntry }, 1, 'p'))).toBe(false);
    expect(bad(ledger('g1', { 'a b': [1, 1, 0, 'p'] }, 1, 'p'))).toBe(false);
    const many = Object.fromEntries(
      Array.from({ length: MAX_ACHIEVEMENT_ENTRIES + 1 }, (_, i) => [`k${i}`, [1, 1, 0, 'p'] as AchievementEntry]),
    );
    expect(bad(ledger('g1', many, 1, 'p'))).toBe(false);
  });

  it('normalization drops a malformed entry alone and sorts keys', () => {
    const raw = {
      ...makeState(),
      achievementLedgers: [
        ledger('g1', { z: [1, 2, 0, 'p'], bad: [9, 1, 0, 'p'] as never, a: [2, 1, 0, 'p'] }, 2, 'p'),
      ],
    };
    expect(normalizeState(raw).achievementLedgers[0]!.e).toEqual({ a: [2, 1, 0, 'p'], z: [1, 2, 0, 'p'] });
  });
});

describe('achievement ledger merge', () => {
  // The same three documents as desktop/tauri/src/core.rs (QuickJS parity).
  const skew = 4_102_444_800_000;
  const a = withLedgers([ledger('g1', { a1: [1, 100, 0, 'A'], a2: [0, 300, 0, 'A'], x: [1, 500, 0, 'A'] }, 500, 'A')]);
  const b = withLedgers([
    ledger('g1', { a1: [0, 200, 0, 'B'], a2: [1, 250, 0, 'B'], b1: [2, 100, 0, 'B'], x: [3, 500, 0, 'A'] }, 600, 'B'),
  ]);
  const c = withLedgers([
    ledger('g1', { a1: [3, skew, 0, 'C'], c1: [1, 50, 7, 'C'] }, 400, 'C'),
    ledger('g2', { z: [1, 10, 0, 'C'] }, 10, 'C'),
  ]);

  it('merges key by key: newest clock wins, a tie goes to the clear, tombstones stay', () => {
    const merged = mergeState(mergeState(a, b), c);
    expect(merged.achievementLedgers.map((row) => row.id)).toEqual(['ach:g1', 'ach:g2']);
    expect(merged.achievementLedgers[0]!.e).toEqual({
      a1: [3, skew, 0, 'C'],
      a2: [0, 300, 0, 'A'],
      b1: [2, 100, 0, 'B'],
      c1: [1, 50, 7, 'C'],
      x: [1, 500, 0, 'A'],
    });
    expect(merged.achievementLedgers[0]!.hlc?.device).toBe('B');
    expect(achievementState(merged, 'g1', 'a2')).toBeNull();
    expect(achievementState(merged, 'g1', 'a1')).toBe('partial');
    expect(achievementState(merged, 'g1', 'missing')).toBeNull();
  });

  it('is commutative, associative and idempotent over random ledgers', () => {
    let seed = 0x5eed;
    const rand = (n: number) => {
      seed = (seed * 1_103_515_245 + 12_345) % 2 ** 31;
      return seed % n;
    };
    const devices = ['A', 'B', 'C'];
    const walls = [1, 2, 3, 1_000, skew];
    const randomState = (): AppState => {
      const ledgers: AchievementLedger[] = [];
      for (const gameId of ['g1', 'g2']) {
        if (rand(4) === 0) continue;
        const e: Record<string, AchievementEntry> = {};
        for (let i = rand(6); i > 0; i--) {
          e[`k${rand(5)}`] = [rand(4) as 0 | 1 | 2 | 3, walls[rand(walls.length)]!, rand(2), devices[rand(3)]!];
        }
        const device = devices[rand(3)]!;
        ledgers.push(ledger(gameId, e, walls[rand(3)]!, device, rand(5) === 0 ? { deleted: true } : {}));
      }
      return withLedgers(ledgers);
    };
    for (let round = 0; round < 300; round++) {
      const [x, y, z] = [randomState(), randomState(), randomState()];
      const xy = mergeState(x, y);
      expect(json(mergeState(y, x))).toBe(json(xy));
      expect(json(mergeState(xy, z))).toBe(json(mergeState(x, mergeState(y, z))));
      expect(json(mergeState(xy, xy))).toBe(json(xy));
      expect(json(mergeState(xy, x))).toBe(json(xy));
      // Settings fill in their field clocks on a merge, so compare the ledgers alone here.
      expect(json(mergeState(x, x).achievementLedgers)).toBe(json(normalizeState(x).achievementLedgers));
    }
  }, 15_000);

  it('fails a merge past the entry cap instead of truncating', () => {
    const half = (from: number) =>
      Object.fromEntries(
        Array.from({ length: MAX_ACHIEVEMENT_ENTRIES / 2 + 1 }, (_, i) => [
          `k${from + i}`,
          [1, 1, 0, 'p'] as AchievementEntry,
        ]),
      );
    const left = withLedgers([ledger('g1', half(0), 1, 'p')]);
    const right = withLedgers([ledger('g1', half(MAX_ACHIEVEMENT_ENTRIES), 1, 'p')]);
    expect(() => mergeState(left, right)).toThrow(/achievementLedgers/);
  });

  it('counts entry clocks among the state’s clocks', () => {
    const state = withLedgers([ledger('g1', { a: [1, skew, 4, 'C'] }, 5, 'p')]);
    expect(stateClocks(state)).toContainEqual({ wall: skew, counter: 4, device: 'C' });
  });
});

describe('track.mark on achievements', () => {
  it('writes the ledger directly, with an exact undo', () => {
    const start = makeState();
    const done = applyAction(start, { kind: 'track.mark', gameId: 'g1', ref: 'ach:81001', state: 'done' }, ctx());
    expect(done.changedCollections).toEqual(['achievementLedgers']);
    expect(done.state.questMarks).toBe(start.questMarks);
    expect(done.state.achievementLedgers).toEqual([
      { id: 'ach:g1', gameId: 'g1', e: { '81001': [1, 1_000_000, 0, 'phone'] }, updatedAt: 1_000_000 },
    ]);
    expect(done.undoAction).toEqual({ kind: 'track.mark', gameId: 'g1', ref: 'ach:81001', state: null });
    expect(
      applyAction(done.state, { kind: 'track.mark', gameId: 'g1', ref: 'ach:81001', state: 'done' }, ctx())
        .changedCollections,
    ).toEqual([]);

    const undone = applyAction(done.state, done.undoAction!, ctx({ now: 2_000_000 }));
    expect(undone.state.achievementLedgers[0]!.e['81001']).toEqual([0, 2_000_000, 0, 'phone']);
    expect(achievementState(undone.state, 'g1', '81001')).toBeNull();
    expect(undone.undoAction).toEqual({ kind: 'track.mark', gameId: 'g1', ref: 'ach:81001', state: 'done' });
  });

  it('mixes quest and achievement marks in one markMany', () => {
    const start = withLedgers([ledger('g1', { a: [2, 5, 0, 'pc'] }, 5, 'pc')]);
    const result = applyAction(
      start,
      {
        kind: 'track.markMany',
        gameId: 'g1',
        marks: [
          { ref: 'archon-ch7-act5', state: 'done' },
          { ref: 'ach:a', state: 'done' },
          { ref: 'ach:b', state: 'partial' },
        ],
      },
      ctx({ now: 3 }),
    );
    expect(result.changedCollections).toEqual(['questMarks', 'achievementLedgers']);
    // A clock behind the entry's still writes a newer entry.
    expect(result.state.achievementLedgers[0]!.e).toEqual({ a: [1, 5, 1, 'phone'], b: [3, 3, 0, 'phone'] });
    expect(result.undoAction).toEqual({
      kind: 'track.markMany',
      gameId: 'g1',
      marks: [
        { ref: 'archon-ch7-act5', state: null },
        { ref: 'ach:a', state: 'skipped' },
        { ref: 'ach:b', state: null },
      ],
    });
  });

  it('stampChanges restamps changed entries with the action clock and keeps removed keys as clears', () => {
    const before = withLedgers([ledger('g1', { a: [1, 5, 0, 'pc'], b: [1, 6, 0, 'pc'] }, 6, 'pc')]);
    const marked = applyAction(
      before,
      { kind: 'track.mark', gameId: 'g1', ref: 'ach:c', state: 'done' },
      ctx({ now: 10 }),
    );
    const history = emptyHistory('phone');
    const stamped = stampChanges(before, marked.state, history, 10);
    expect(stamped.state.achievementLedgers[0]!.e).toEqual({
      a: [1, 5, 0, 'pc'],
      b: [1, 6, 0, 'pc'],
      c: [1, stamped.clock.wall, stamped.clock.counter, 'phone'],
    });
    // An undo that restores the old map, without `c`, clears it rather than dropping the key.
    const restored = { ...stamped.state, achievementLedgers: before.achievementLedgers };
    const again = stampChanges(stamped.state, restored, { ...history, clock: stamped.clock }, 11);
    expect(again.state.achievementLedgers[0]!.e.c).toEqual([0, again.clock.wall, again.clock.counter, 'phone']);
    expect(again.state.achievementLedgers[0]!.e.a).toEqual([1, 5, 0, 'pc']);
  });
});

describe('ledger undo history', () => {
  /** One store-style write: apply, stamp, journal. */
  function tick(state: AppState, history: LocalHistory, ref: string, at: number) {
    const applied = applyAction(state, { kind: 'track.mark', gameId: 'g1', ref, state: 'done' }, ctx({ now: at }));
    const stamped = stampChanges(state, applied.state, history, at);
    const recorded = recordAction({ ...history, clock: stamped.clock }, state, stamped.state, 'Mark', at, `j${at}`);
    return { state: stamped.state, history: recorded };
  }
  function undo(state: AppState, history: LocalHistory, index: number, at: number) {
    const entry = history.journal[index]!;
    const reverted = undoAction(state, entry, history.journal.slice(index + 1));
    return stampChanges(state, reverted, history, at).state;
  }

  it('journals only the changed entries of a large ledger', () => {
    const big = Object.fromEntries(
      Array.from({ length: 5_000 }, (_, i) => [`k${i}`, [1, 1, 0, 'pc'] as AchievementEntry]),
    );
    const start = withLedgers([ledger('g1', big, 1, 'pc')]);
    const history = emptyHistory('phone');
    const { history: after } = tick(start, history, 'ach:new', 100);
    expect(after.journal).toHaveLength(1);
    expect(jsonBytes(after.journal) - jsonBytes(history.journal)).toBeLessThan(1_000);
    expect(after.journal[0]!.changes[0]!.after).toEqual({
      id: 'ach:g1',
      gameId: 'g1',
      deviceId: 'phone',
      e: { new: [1, 100, 1, 'phone'] },
    });
  });

  it('undoes one achievement without touching a later tick of another', () => {
    let state = makeState();
    let history = emptyHistory('phone');
    ({ state, history } = tick(state, history, 'ach:a', 100));
    ({ state, history } = tick(state, history, 'ach:b', 200));
    const undone = undo(state, history, 0, 300);
    expect(achievementState(undone, 'g1', 'a')).toBeNull();
    expect(achievementState(undone, 'g1', 'b')).toBe('done');
    // The undone entry is a cleared tombstone with a new clock, so a peer's tick cannot return.
    expect(undone.achievementLedgers[0]!.e.a![0]).toBe(0);
    expect(undone.achievementLedgers[0]!.e.a![1]).toBeGreaterThanOrEqual(300);
    expect(json(mergeState(undone, state).achievementLedgers)).toBe(json(normalizeState(undone).achievementLedgers));

    // A later edit to the same entry protects it from the earlier undo.
    let again = makeState();
    let journal = emptyHistory('phone');
    ({ state: again, history: journal } = tick(again, journal, 'ach:a', 100));
    const cleared = applyAction(
      again,
      { kind: 'track.mark', gameId: 'g1', ref: 'ach:a', state: 'skipped' },
      ctx({ now: 150 }),
    );
    const stamped = stampChanges(again, cleared.state, journal, 150);
    journal = recordAction({ ...journal, clock: stamped.clock }, again, stamped.state, 'Skip', 150, 'j150');
    expect(achievementState(undo(stamped.state, journal, 0, 300), 'g1', 'a')).toBe('skipped');
  });
});
