import { describe, expect, it } from 'vitest';
import {
  ACTION_SPECS,
  AppActionSchema,
  applyAction,
  eventRef,
  eventStatus,
  markTarget,
  parseNodeRef,
  type ActionContext,
  type AppAction,
} from '../src/actions';
import { questMarkId } from '../src/quests';
import type { AppState, QuestMark } from '../src/types';
import { makeEvent, makeGame, makeResource, makeSnapshot, makeState, makeTask } from './helpers';

let ids = 0;
function ctx(over: Partial<ActionContext> = {}): ActionContext {
  return { via: 'ui', now: 1_000_000, makeId: () => `id${++ids}`, ...over };
}

function mark(over: Partial<QuestMark>): QuestMark {
  return { id: 'g1|q', gameId: 'g1', questId: 'q', state: 'done', updatedAt: 10, ...over };
}

/** Applies the action, then its undo, and returns both states. */
function roundTrip(state: AppState, action: AppAction) {
  const done = applyAction(state, action, ctx());
  expect(done.undoAction).toBeDefined();
  const undone = applyAction(done.state, done.undoAction!, ctx({ now: 2_000_000 }));
  return { done, undone };
}

describe('node refs', () => {
  it('parses every kind', () => {
    expect(parseNodeRef('archon-ch7-act5')).toEqual({ kind: 'quest', questId: 'archon-ch7-act5' });
    expect(parseNodeRef('archon-ch7-act5|2')).toEqual({ kind: 'quest', questId: 'archon-ch7-act5', partId: '2' });
    expect(parseNodeRef('my:abc|1')).toEqual({ kind: 'custom', questId: 'my:abc', partId: '1' });
    expect(parseNodeRef('ev:genshin:21970')).toEqual({ kind: 'event', sourceKey: 'genshin:21970' });
    expect(parseNodeRef('ev:id:e1')).toEqual({ kind: 'eventId', eventId: 'e1' });
    expect(parseNodeRef('ser:chapter-vii')).toEqual({ kind: 'series', slug: 'chapter-vii' });
    expect(parseNodeRef('ach:84517')).toEqual({ kind: 'achievement', id: '84517' });
    expect(parseNodeRef('u:x')).toEqual({ kind: 'user', id: 'x' });
  });

  it('rejects malformed refs', () => {
    for (const bad of ['', 'Archon Act', 'a|1|2', 'a|', 'ev:', 'ev:a|b', 'ev:id:', 'my:', 'ser:', 'x'.repeat(401)])
      expect(parseNodeRef(bad), bad).toBeNull();
  });

  it('marks quests, parts, events and series, but not achievements or user groups yet', () => {
    expect(markTarget('q|3')).toEqual({ questId: 'q', partId: '3' });
    expect(markTarget('ev:genshin:1')).toEqual({ questId: 'ev:genshin:1' });
    expect(markTarget('ser:x')).toEqual({ questId: 'ser:x' });
    expect(markTarget('ach:1')).toBeNull();
    expect(markTarget('u:1')).toBeNull();
    expect(markTarget(`ev:${'k'.repeat(200)}`)).toBeNull();
  });

  it('refers to an event by source when it has one that fits', () => {
    expect(eventRef(makeEvent({ sourceKey: 'genshin:21970' }))).toBe('ev:genshin:21970');
    expect(eventRef(makeEvent({ id: 'e9' }))).toBe('ev:id:e9');
    expect(eventRef(makeEvent({ id: 'e9', sourceKey: 'k'.repeat(200) }))).toBe('ev:id:e9');
  });
});

describe('track.mark and track.markMany', () => {
  it('writes an absolute state and is idempotent', () => {
    const action: AppAction = { kind: 'track.mark', gameId: 'g1', ref: 'archon-ch7-act5|1', state: 'done' };
    const once = applyAction(makeState(), action, ctx());
    expect(once.changedCollections).toEqual(['questMarks']);
    expect(once.state.questMarks).toEqual([
      {
        id: 'g1|archon-ch7-act5|1',
        gameId: 'g1',
        questId: 'archon-ch7-act5',
        partId: '1',
        state: 'done',
        updatedAt: 1_000_000,
      },
    ]);
    const twice = applyAction(once.state, action, ctx({ now: 5 }));
    expect(twice.state).toBe(once.state);
    expect(twice.changedCollections).toEqual([]);
    expect(twice.undoAction).toBeUndefined();
  });

  it('clears to a tombstone, and undo brings the old state back', () => {
    const start = makeState({ questMarks: [mark({ state: 'partial' })] });
    const { done, undone } = roundTrip(start, { kind: 'track.mark', gameId: 'g1', ref: 'q', state: null });
    expect(done.state.questMarks[0]).toMatchObject({ deleted: true, state: 'partial' });
    expect(done.undoAction).toEqual({ kind: 'track.mark', gameId: 'g1', ref: 'q', state: 'partial' });
    expect(undone.state.questMarks[0]).toMatchObject({ state: 'partial' });
    expect(undone.state.questMarks[0]?.deleted).toBeUndefined();
  });

  it('treats a tombstone as no mark, so clearing it again is a no-op', () => {
    const start = makeState({ questMarks: [mark({ deleted: true })] });
    expect(applyAction(start, { kind: 'track.mark', gameId: 'g1', ref: 'q', state: null }, ctx()).state).toBe(start);
  });

  it('applies many marks in one change, skipping refs it cannot store', () => {
    const start = makeState({ questMarks: [mark({ id: 'g1|a', questId: 'a', state: 'done' })] });
    const result = applyAction(
      start,
      {
        kind: 'track.markMany',
        gameId: 'g1',
        marks: [
          { ref: 'a', state: 'done' },
          { ref: 'b', state: 'skipped' },
          { ref: 'u:1', state: 'done' },
          { ref: 'ev:genshin:1', state: 'partial' },
        ],
      },
      ctx(),
    );
    expect(result.state.questMarks.map((row) => [row.id, row.state])).toEqual([
      ['g1|a', 'done'],
      ['g1|b', 'skipped'],
      ['g1|ev:genshin:1', 'partial'],
    ]);
    expect(result.undoAction).toEqual({
      kind: 'track.markMany',
      gameId: 'g1',
      marks: [
        { ref: 'b', state: null },
        { ref: 'ev:genshin:1', state: null },
      ],
    });
    const undone = applyAction(result.state, result.undoAction!, ctx());
    expect(undone.state.questMarks.filter((row) => !row.deleted).map((row) => row.id)).toEqual(['g1|a']);
  });

  it('undoes to the state before the action when one ref is written twice', () => {
    const result = applyAction(
      makeState(),
      {
        kind: 'track.markMany',
        gameId: 'g1',
        marks: [
          { ref: 'q', state: 'partial' },
          { ref: 'q', state: 'done' },
        ],
      },
      ctx(),
    );
    expect(result.state.questMarks[0]?.state).toBe('done');
    expect(result.undoAction).toEqual({ kind: 'track.mark', gameId: 'g1', ref: 'q', state: null });
  });
});

describe('energy actions', () => {
  const game = makeGame();
  const resource = makeResource({ cap: 200, regenMinutes: 8 });

  it('sets an absolute, clamped value and undoes to the projected one', () => {
    const start = makeState({
      games: [game],
      resources: [resource],
      snapshots: [makeSnapshot({ value: 50, takenAt: 1_000_000 })],
    });
    const { done, undone } = roundTrip(start, { kind: 'energy.set', resourceId: 'r1', value: 999 });
    expect(done.changedCollections).toEqual(['snapshots']);
    expect(done.state.snapshots.at(-1)).toMatchObject({ value: 200, provenance: { kind: 'manual' } });
    expect(undone.state.snapshots.at(-1)?.value).toBe(50);
  });

  it('dates an OCR reading from when it was seen', () => {
    const start = makeState({ games: [game], resources: [resource] });
    const result = applyAction(
      start,
      { kind: 'energy.set', resourceId: 'r1', value: 120 },
      ctx({ via: 'ocr', observedAt: 900_000 }),
    );
    expect(result.state.snapshots[0]).toMatchObject({
      takenAt: 900_000,
      provenance: { kind: 'screenshot', observedAt: 900_000 },
    });
  });

  it('spends once per press, even when the press is replayed', () => {
    const start = makeState({
      games: [game],
      resources: [resource],
      snapshots: [makeSnapshot({ value: 160, takenAt: 1_000_000 })],
    });
    const spend: AppAction = { kind: 'energy.spend', resourceId: 'r1', amount: 40, opId: 'press-1' };
    const once = applyAction(start, spend, ctx());
    expect(once.state.snapshots.at(-1)).toMatchObject({ id: 'op:press-1', value: 120 });
    const replay = applyAction(once.state, spend, ctx({ now: 1_000_500 }));
    expect(replay.state).toBe(once.state);
    expect(once.undoAction).toEqual({ kind: 'energy.set', resourceId: 'r1', value: 160 });
  });

  it('does nothing for an unknown or deleted resource', () => {
    const start = makeState({ resources: [makeResource({ deleted: true })] });
    expect(applyAction(start, { kind: 'energy.set', resourceId: 'r1', value: 5 }, ctx()).state).toBe(start);
    expect(applyAction(start, { kind: 'energy.spend', resourceId: 'nope', amount: 5, opId: 'x' }, ctx()).state).toBe(
      start,
    );
  });
});

describe('daily.complete and code.redeem', () => {
  it('completes a daily absolutely, keeping count progress, with an inverse undo', () => {
    const start = makeState({
      tasks: [makeTask()],
      completions: [
        { id: 't1|2026-12-06', taskId: 't1', periodKey: '2026-12-06', done: false, countDone: 2, updatedAt: 1 },
      ],
    });
    const { done, undone } = roundTrip(start, {
      kind: 'daily.complete',
      taskId: 't1',
      periodKey: '2026-12-06',
      done: true,
    });
    expect(done.state.completions[0]).toMatchObject({ done: true, countDone: 2 });
    expect(done.undoAction).toEqual({ kind: 'daily.complete', taskId: 't1', periodKey: '2026-12-06', done: false });
    expect(undone.state.completions[0]?.done).toBe(false);
    expect(
      applyAction(done.state, { kind: 'daily.complete', taskId: 't1', periodKey: '2026-12-06', done: true }, ctx())
        .state,
    ).toBe(done.state);
  });

  it('marks a code redeemed and back, and ignores unknown codes', () => {
    const start = makeState({ games: [makeGame({ codes: [{ id: 'c1', code: 'HourofRuin', addedAt: 1 }] })] });
    const { done, undone } = roundTrip(start, { kind: 'code.redeem', gameId: 'g1', codeId: 'c1', redeemed: true });
    expect(done.state.games[0]?.codes?.[0]?.redeemed).toBe(true);
    expect(done.changedCollections).toEqual(['games']);
    expect(undone.state.games[0]?.codes?.[0]?.redeemed).toBe(false);
    expect(applyAction(start, { kind: 'code.redeem', gameId: 'g1', codeId: 'zz', redeemed: true }, ctx()).state).toBe(
      start,
    );
  });
});

describe('eventStatus', () => {
  const event = makeEvent({ id: 'e1', gameId: 'g1', sourceKey: 'genshin:21970' });
  const bySource = questMarkId('g1', 'ev:genshin:21970');
  const byId = questMarkId('g1', 'ev:id:e1');

  it('falls back to the legacy row fields while no mark exists', () => {
    expect(eventStatus(makeState(), { ...event, done: true })).toBe('done');
    expect(eventStatus(makeState(), { ...event, partsDone: 1 })).toBe('partial');
    expect(eventStatus(makeState(), event)).toBe('none');
  });

  it('lets a mark override the legacy fields, including a cleared one', () => {
    expect(
      eventStatus(makeState({ questMarks: [mark({ id: bySource, state: 'partial' })] }), { ...event, done: true }),
    ).toBe('partial');
    expect(
      eventStatus(makeState({ questMarks: [mark({ id: bySource, deleted: true })] }), { ...event, done: true }),
    ).toBe('none');
    expect(eventStatus(makeState({ questMarks: [mark({ id: byId, state: 'skipped' })] }), event)).toBe('none');
  });

  it('reads the newer of the source and id marks', () => {
    const marks = [
      mark({ id: bySource, state: 'done', updatedAt: 20 }),
      mark({ id: byId, state: 'partial', updatedAt: 10 }),
    ];
    expect(eventStatus(makeState({ questMarks: marks }), event)).toBe('done');
    const hlcNewer = [
      mark({ id: bySource, state: 'done', updatedAt: 20 }),
      mark({ id: byId, state: 'partial', updatedAt: 10, hlc: { wall: 30, counter: 0, device: 'd' } }),
    ];
    expect(eventStatus(makeState({ questMarks: hlcNewer }), event)).toBe('partial');
  });

  it('ignores marks of another game or event', () => {
    const marks = [mark({ id: questMarkId('g2', 'ev:genshin:21970') }), mark({ id: questMarkId('g1', 'ev:id:e2') })];
    expect(eventStatus(makeState({ questMarks: marks }), event)).toBe('none');
  });

  it('reads what the track action writes for an event', () => {
    const written = applyAction(
      makeState(),
      { kind: 'track.mark', gameId: 'g1', ref: eventRef(event), state: 'done' },
      ctx(),
    );
    expect(eventStatus(written.state, event)).toBe('done');
  });
});

describe('the registry', () => {
  it('describes every action kind the schema accepts', () => {
    const kinds = AppActionSchema.options.map((option) => option.shape.kind.value).sort();
    expect(Object.keys(ACTION_SPECS).sort()).toEqual(kinds);
    for (const [kind, spec] of Object.entries(ACTION_SPECS)) expect(spec.kind).toBe(kind);
  });

  it('validates actions arriving from another runtime', () => {
    expect(AppActionSchema.safeParse({ kind: 'track.mark', gameId: 'g1', ref: 'q', state: 'done' }).success).toBe(true);
    expect(AppActionSchema.safeParse({ kind: 'track.mark', gameId: 'g1', ref: 'q', state: 'toggle' }).success).toBe(
      false,
    );
    expect(AppActionSchema.safeParse({ kind: 'energy.spend', resourceId: 'r1', amount: -5, opId: 'x' }).success).toBe(
      false,
    );
    expect(AppActionSchema.safeParse({ kind: 'nuke' }).success).toBe(false);
  });
});
