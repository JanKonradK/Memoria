import { describe, expect, it } from 'vitest';
import { applyAction } from '../src/actions';
import { QuestCatalogSchema, type CatalogQuest } from '../src/quests';
import {
  buildGameTree,
  catalogRegions,
  catalogSeries,
  catalogVersions,
  compareVersions,
  flattenVisibleTree,
  latestCatalogVersion,
  MAX_FAN_OUT,
  nextUnlockedStoryLeaves,
  planCatchUpBeforeVersion,
  planCatchUpByGroup,
  planNodeTick,
  planRequiresClosure,
  seriesRef,
  storyHasAnyMark,
  type GameTreeInput,
  type TreeFeedMeta,
} from '../src/tree';
import type { AppState, CustomQuest, GameEvent, Note, QuestMark } from '../src/types';
import { makeEvent, makeState } from './helpers';

const GAMES = ['genshin', 'hsr', 'zzz', 'wuwa'] as const;
// The real bundled catalogs, so the tree is tested on the shapes it ships with.
const catalogs = Object.fromEntries(
  await Promise.all(
    GAMES.map(async (game) => {
      const data: unknown = await import(`../../app/src/data/quests/${game}.json`);
      return [game, QuestCatalogSchema.parse((data as { default: unknown }).default).quests] as const;
    }),
  ),
) as Record<(typeof GAMES)[number], CatalogQuest[]>;

const NOW = Date.parse('2026-12-06T12:00:00Z');
const DAY = 86_400_000;

const mark = (ref: string, state: QuestMark['state'], over: Partial<QuestMark> = {}): QuestMark => {
  const [questId, partId] = ref.split('|');
  return {
    id: partId != null ? `g1|${questId}|${partId}` : `g1|${questId}`,
    gameId: 'g1',
    questId: questId!,
    ...(partId != null ? { partId } : {}),
    state,
    updatedAt: 1,
    ...over,
  };
};
const event = (over: Partial<GameEvent>): GameEvent =>
  makeEvent({ type: 'event', start: NOW - DAY, end: NOW + 7 * DAY, ...over });
const custom = (over: Partial<CustomQuest>): CustomQuest => ({
  id: 'c1',
  gameId: 'g1',
  title: 'Custom',
  kind: 'side',
  updatedAt: 1,
  ...over,
});
const note = (over: Partial<Note>): Note => ({
  id: 'n1',
  gameId: 'g1',
  title: 'Note',
  body: '',
  sort: 0,
  updatedAt: 1,
  ...over,
});

function tree(over: Omit<Partial<GameTreeInput>, 'state'> & { state?: Partial<AppState> } = {}) {
  return buildGameTree({
    gameId: 'g1',
    presetKey: 'genshin',
    catalog: catalogs.genshin,
    now: NOW,
    ...over,
    state: makeState(over.state),
  });
}

describe('story lane', () => {
  it.each(GAMES)('builds series → quest → part for %s from the real catalog', (game) => {
    const catalog = catalogs[game];
    const built = tree({ presetKey: game, catalog });
    const story = built.lanes.find((lane) => lane.lane === 'story')!;
    expect(story.children.length).toBe(new Set(catalog.map((quest) => seriesRef(quest.series))).size);
    const quests = story.children.flatMap((series) => series.children);
    expect(quests.map((item) => item.ref).sort()).toEqual(catalog.map((quest) => quest.id).sort());
    const parts = catalog.reduce((sum, quest) => sum + quest.parts.length, 0);
    expect(built.summary.lanes.story).toEqual({ done: 0, total: parts });
    const first = catalog[0]!;
    expect(built.nodesByRef.get(`${first.id}|${first.parts[0]!.id}`)).toMatchObject({
      kind: 'part',
      depth: 3,
      lane: 'story',
    });
  });

  it('keeps ZZZ permanent pools as their own series', () => {
    const built = tree({ presetKey: 'zzz', catalog: catalogs.zzz });
    expect(built.nodesByRef.get('ser:agent-trust-hangouts')?.children).toHaveLength(60);
  });

  it('rolls marks up, and a quest-level mark covers its parts', () => {
    const built = tree({
      state: { questMarks: [mark('archon-ch7-act5|1', 'done'), mark('archon-ch7-act6', 'done')] },
    });
    expect(built.nodesByRef.get('archon-ch7-act5')).toMatchObject({ status: 'partial', counts: { done: 1, total: 3 } });
    expect(built.nodesByRef.get('archon-ch7-act6|3')).toMatchObject({ status: 'done', coveredBy: 'archon-ch7-act6' });
    expect(built.nodesByRef.get('ser:chapter-vii')!.status).toBe('partial');
  });
});

describe('events, endgame and Miliastra lanes', () => {
  const feed: { events: TreeFeedMeta[]; renamed: Record<string, string> } = {
    events: [
      { sourceKey: 'genshin:flag', flagship: true },
      { sourceKey: 'genshin:sub', parent: 'genshin:flag' },
      { sourceKey: 'genshin:ley', passive: true },
      { sourceKey: 'genshin:abyss-now', family: 'genshin:spiral-abyss' },
      { sourceKey: 'genshin:abyss-next', family: 'genshin:spiral-abyss' },
      { sourceKey: 'genshin:theater-next', family: 'genshin:imaginarium-theater' },
      { sourceKey: 'genshin:21970', quest: { id: 'archon-ch7-act5', part: '1' } },
      { sourceKey: 'genshin:new-name', flagship: true },
    ],
    renamed: { 'genshin:old-name': 'genshin:new-name' },
  };
  const events = [
    event({ id: 'sub', name: 'Sub event', sourceKey: 'genshin:sub', start: NOW - 2 * DAY }),
    event({ id: 'flag', name: 'Grand Defense', sourceKey: 'genshin:flag', start: NOW }),
    event({ id: 'ley', name: 'Ley Line Overflow', sourceKey: 'genshin:ley' }),
    event({ id: 'banner', name: 'Banner', type: 'banner', sourceKey: 'genshin:banner' }),
    event({ id: 'maint', name: 'Maintenance', type: 'maintenance' }),
    event({ id: 'old', name: 'Ended', end: NOW - DAY }),
    event({ id: 'a1', name: 'Spiral Abyss', type: 'cycle', sourceKey: 'genshin:abyss-now' }),
    event({
      id: 'a2',
      name: 'Spiral Abyss',
      type: 'cycle',
      sourceKey: 'genshin:abyss-next',
      start: NOW + 9 * DAY,
      end: NOW + 40 * DAY,
    }),
    event({
      id: 't1',
      name: 'Imaginarium Theater',
      type: 'cycle',
      sourceKey: 'genshin:theater-next',
      start: NOW + DAY,
      end: NOW + 30 * DAY,
    }),
    event({ id: 'hour', name: 'Hour of Ruin reward', sourceKey: 'genshin:21970' }),
    event({ id: 'mil', name: 'Miliastra trial', category: 'miliastra' }),
    event({ id: 'renamed', name: 'Renamed', sourceKey: 'genshin:old-name', start: NOW + DAY }),
  ];

  it('puts flagships first with their sub-events, and passive bonuses in Active now', () => {
    const built = tree({ state: { events }, feed });
    const lane = built.lanes.find((item) => item.lane === 'events')!;
    expect(lane.children.map((item) => item.ref)).toEqual([
      'ev:genshin:flag',
      'ev:genshin:new-name',
      'ev:genshin:21970',
    ]);
    expect(lane.children[0]!.children.map((item) => item.ref)).toEqual(['ev:genshin:sub']);
    expect(built.activeNow).toEqual([
      expect.objectContaining({ ref: 'ev:genshin:ley', title: 'Ley Line Overflow', eventId: 'ley' }),
    ]);
    expect(built.nodesByRef.has('ev:genshin:ley')).toBe(false);
    expect(built.nodesByRef.has('ev:genshin:banner')).toBe(false);
    expect(built.nodesByRef.has('ev:id:old')).toBe(false);
  });

  it('applies feed renames at read time, including marks under the new key', () => {
    const built = tree({
      state: { events, questMarks: [mark('ev:genshin:new-name', 'partial')] },
      feed,
    });
    expect(built.nodesByRef.get('ev:genshin:new-name')).toMatchObject({
      flagship: true,
      own: 'partial',
      status: 'partial',
    });
  });

  it('keeps one endgame leaf per family: the running cycle, else the next', () => {
    const built = tree({ state: { events }, feed });
    expect(
      built.lanes.find((item) => item.lane === 'endgame')!.children.map((item) => [item.ref, item.family]),
    ).toEqual([
      ['ev:genshin:abyss-now', 'genshin:spiral-abyss'],
      ['ev:genshin:theater-next', 'genshin:imaginarium-theater'],
    ]);
  });

  it('derives done from the quest an event rewards, without writing anything', () => {
    const marks = [mark('archon-ch7-act5|1', 'done')];
    const built = tree({ state: { events, questMarks: marks }, feed });
    expect(built.nodesByRef.get('ev:genshin:21970')).toMatchObject({
      status: 'done',
      own: null,
      derived: 'quest',
      derivedFrom: 'archon-ch7-act5|1',
    });
    // The player's own mark wins over the derived state.
    const own = tree({ state: { events, questMarks: [...marks, mark('ev:genshin:21970', 'partial')] }, feed });
    expect(own.nodesByRef.get('ev:genshin:21970')).toMatchObject({ status: 'partial' });
    expect(own.nodesByRef.get('ev:genshin:21970')!.derived).toBeUndefined();
    // A cleared own mark (an Undo) reads the quest again.
    const cleared = tree({
      state: { events, questMarks: [...marks, mark('ev:genshin:21970', 'partial', { deleted: true })] },
      feed,
    });
    expect(cleared.nodesByRef.get('ev:genshin:21970')).toMatchObject({ status: 'done', derived: 'quest' });
  });

  it('hides Miliastra until it is turned on or has progress, and only for Genshin', () => {
    expect(tree({ state: { events }, feed }).lanes.map((item) => item.lane)).toEqual(['story', 'events', 'endgame']);
    expect(tree({ state: { events }, feed }).nodesByRef.has('ev:id:mil')).toBe(false);
    expect(tree({ state: { events }, feed, showMiliastra: true }).nodesByRef.get('ev:id:mil')?.lane).toBe('miliastra');
    const touched = tree({ state: { events, questMarks: [mark('ev:id:mil', 'done')] }, feed });
    expect(touched.lanes.map((item) => item.lane)).toContain('miliastra');
    const hsr = tree({ presetKey: 'hsr', catalog: catalogs.hsr, state: { events }, feed, showMiliastra: true });
    expect(hsr.lanes.map((item) => item.lane)).not.toContain('miliastra');
  });

  it('works for a game without a catalog', () => {
    const built = buildGameTree({ gameId: 'g1', presetKey: 'uma', state: makeState({ events }), now: NOW });
    expect(built.lanes.find((item) => item.lane === 'story')!.children).toEqual([]);
    expect(built.summary.lanes.events.total).toBeGreaterThan(0);
  });
});

describe('custom quests, loose ends and notes', () => {
  it('attaches custom quests and notes to their nodes, the rest to Loose ends and the notes list', () => {
    const built = tree({
      state: {
        customQuests: [
          custom({
            id: 'chests',
            title: 'Open the chests',
            parentRef: 'archon-ch7-act5|2',
            parts: [{ id: 'a', title: 'East' }],
          }),
          custom({ id: 'grp', title: 'Weekly chores', nodeKind: 'group' }),
          custom({ id: 'inner', title: 'Inner', parentRef: 'my:grp' }),
          custom({ id: 'orphan', title: 'Gone', parentRef: 'ev:genshin:archived', parentTitle: 'Old event' }),
          custom({ id: 'other', title: 'Other account', gameId: 'g2' }),
        ],
        notes: [
          note({ id: 'n1', attachRef: 'archon-ch7-act5' }),
          note({ id: 'n2', attachRef: 'ev:genshin:archived' }),
          note({ id: 'n3' }),
          note({ id: 'n4', gameId: null }),
        ],
      },
    });
    expect(built.nodesByRef.get('archon-ch7-act5|2')!.children.map((item) => item.ref)).toEqual(['my:chests']);
    expect(built.nodesByRef.get('my:chests')).toMatchObject({ depth: 4, parentRef: 'archon-ch7-act5|2' });
    expect(built.nodesByRef.get('my:chests|a')).toMatchObject({ kind: 'part', depth: 5 });
    expect(built.nodesByRef.get('ser:my-quests')!.children.map((item) => item.ref)).toEqual(['my:grp']);
    expect(built.nodesByRef.get('my:grp')!.children.map((item) => item.ref)).toEqual(['my:inner']);
    expect(built.looseEnds.map((item) => item.ref)).toEqual(['my:orphan']);
    expect(built.nodesByRef.has('my:other')).toBe(false);
    expect(built.nodesByRef.get('archon-ch7-act5')!.notes.map((item) => item.id)).toEqual(['n1']);
    expect(built.unattachedNotes.map((item) => item.id)).toEqual(['n2', 'n3']);
    expect(built.summary).toMatchObject({ looseEnds: 1, unattachedNotes: 2 });
  });

  it('sends a cycle of custom parents to Loose ends instead of looping', () => {
    const built = tree({
      catalog: [],
      state: {
        customQuests: [
          custom({ id: 'a', nodeKind: 'group', parentRef: 'my:b' }),
          custom({ id: 'b', nodeKind: 'group', parentRef: 'my:a' }),
        ],
      },
    });
    expect(built.looseEnds.map((item) => item.ref).sort()).toEqual(['my:a', 'my:b']);
  });
});

describe('flattenVisibleTree', () => {
  const built = tree({ state: { questMarks: [mark('archon-ch7-act6', 'done')] } });

  it('shows lanes as open headers and children only when expanded', () => {
    const { rows } = flattenVisibleTree(built, { expanded: new Set(['ser:chapter-vii']) });
    expect(rows[0]).toMatchObject({ ref: 'lane:story', indent: 0, expanded: true });
    const act5 = rows.find((row) => row.ref === 'archon-ch7-act5')!;
    expect(act5).toMatchObject({ depth: 2, indent: 2, expanded: false, hasChildren: true });
    expect(rows.some((row) => row.ref === 'archon-ch7-act5|1')).toBe(false);
  });

  it('caps the indent at two levels and zooms in with breadcrumbs', () => {
    const deep = flattenVisibleTree(built, { expanded: new Set(['ser:chapter-vii', 'archon-ch7-act5']) });
    expect(deep.rows.find((row) => row.ref === 'archon-ch7-act5|1')).toMatchObject({ depth: 3, indent: 2 });
    expect(Math.max(...deep.rows.map((row) => row.indent))).toBe(2);
    const zoomed = flattenVisibleTree(built, { expanded: new Set(), zoomRef: 'archon-ch7-act5' });
    expect(zoomed.breadcrumbs).toEqual([
      { ref: 'lane:story', title: 'Story' },
      { ref: 'ser:chapter-vii', title: 'Chapter VII' },
      { ref: 'archon-ch7-act5', title: 'Hour of Ruin' },
    ]);
    expect(zoomed.rows.map((row) => [row.ref, row.indent])).toEqual([
      ['archon-ch7-act5|1', 0],
      ['archon-ch7-act5|2', 0],
      ['archon-ch7-act5|3', 0],
    ]);
  });

  it('filters by lane, hides done rows and opens the branches of search matches', () => {
    const lane = flattenVisibleTree(built, { expanded: new Set(), lane: 'story' });
    expect(lane.rows[0]).toMatchObject({ kind: 'series', indent: 0 });
    const hidden = flattenVisibleTree(built, { expanded: new Set(['ser:chapter-vii']), hideDone: true });
    expect(hidden.rows.some((row) => row.ref === 'archon-ch7-act6')).toBe(false);
    expect(hidden.rows.some((row) => row.ref === 'archon-ch7-act5')).toBe(true);
    const found = flattenVisibleTree(built, { expanded: new Set(), search: 'melting snow' });
    expect(found.rows.map((row) => row.ref)).toEqual([
      'lane:story',
      'ser:chapter-vii',
      'archon-ch7-act5',
      'archon-ch7-act5|2',
    ]);
    expect(found.rows.at(-1)!.match).toBe(true);
  });
});

describe('planNodeTick', () => {
  it('ticks a parent with one covering mark, and unticking it restores the children', () => {
    const state = makeState({ questMarks: [mark('archon-ch7-act5|1', 'done')] });
    const built = tree({ state });
    const plan = planNodeTick(built, state, 'g1', 'archon-ch7-act5', 'done');
    expect(plan).toEqual({
      action: { kind: 'track.mark', gameId: 'g1', ref: 'archon-ch7-act5', state: 'done' },
      fanOutCount: 0,
      requiresConfirm: false,
    });
    const ticked = applyAction(state, plan.action!, { via: 'ui', now: 5, makeId: () => 'x' }).state;
    expect(tree({ state: ticked }).nodesByRef.get('archon-ch7-act5')!.counts).toEqual({ done: 3, total: 3 });
    const untick = planNodeTick(tree({ state: ticked }), ticked, 'g1', 'archon-ch7-act5', null);
    const reopened = applyAction(ticked, untick.action!, { via: 'ui', now: 6, makeId: () => 'x' }).state;
    expect(tree({ state: reopened }).nodesByRef.get('archon-ch7-act5')).toMatchObject({
      status: 'partial',
      counts: { done: 1, total: 3 },
    });
  });

  it('fans out when a child under a covering mark is unticked, keeping the rest done', () => {
    const state = makeState({ questMarks: [mark('archon-ch7-act6', 'done'), mark('archon-ch7-act6|2', 'done')] });
    const built = tree({ state });
    const plan = planNodeTick(built, state, 'g1', 'archon-ch7-act6|4', null);
    expect(plan.fanOutCount).toBe(6);
    expect(plan.requiresConfirm).toBe(false);
    expect(plan.toastText).toBe('A Yesterday Sent From Beyond reopened · 6 kept done');
    expect(plan.action).toEqual({
      kind: 'track.markMany',
      gameId: 'g1',
      marks: [
        { ref: 'archon-ch7-act6', state: null },
        { ref: 'archon-ch7-act6|1', state: 'done' },
        { ref: 'archon-ch7-act6|3', state: 'done' },
        { ref: 'archon-ch7-act6|5', state: 'done' },
        { ref: 'archon-ch7-act6|6', state: 'done' },
        { ref: 'archon-ch7-act6|7', state: 'done' },
      ],
    });
    const after = applyAction(state, plan.action!, { via: 'ui', now: 5, makeId: () => 'x' });
    const rebuilt = tree({ state: after.state });
    expect(rebuilt.nodesByRef.get('archon-ch7-act6')).toMatchObject({
      status: 'partial',
      counts: { done: 6, total: 7 },
    });
    expect(rebuilt.nodesByRef.get('archon-ch7-act6|4')!.status).toBe('todo');
    // One undo puts the covering mark back.
    const undone = applyAction(after.state, after.undoAction!, { via: 'ui', now: 6, makeId: () => 'x' }).state;
    expect(tree({ state: undone }).nodesByRef.get('archon-ch7-act6|4')!.status).toBe('done');
  });

  it('asks first past 50 siblings and refuses past 200', () => {
    const zzz = makeState({ questMarks: [mark('ser:agent-trust-hangouts', 'done')] });
    const built = tree({ presetKey: 'zzz', catalog: catalogs.zzz, state: zzz });
    const plan = planNodeTick(built, zzz, 'g1', 'trust-alexandrina-sebastiane', null);
    expect(plan).toMatchObject({ fanOutCount: 59, requiresConfirm: true });
    expect(plan.action?.kind).toBe('track.markMany');

    const many = Array.from({ length: MAX_FAN_OUT + 2 }, (_, i) => custom({ id: `t${i}`, parentRef: 'my:big' }));
    const big = makeState({
      customQuests: [custom({ id: 'big', title: 'Big group', nodeKind: 'group' }), ...many],
      questMarks: [mark('my:big', 'done')],
    });
    const refused = planNodeTick(tree({ catalog: [], state: big }), big, 'g1', 'my:t0', null);
    expect(refused).toMatchObject({ action: null, fanOutCount: MAX_FAN_OUT + 1, requiresConfirm: false });
    expect(refused.toastText).toMatch(/Big group covers 201 items/);
  });

  it('explains a derived tick instead of writing, and ignores unknown nodes and no-ops', () => {
    const state = makeState({
      events: [event({ id: 'hour', sourceKey: 'genshin:21970', name: 'Hour of Ruin reward' })],
      questMarks: [mark('archon-ch7-act5|1', 'done')],
    });
    const built = tree({
      state,
      feed: { events: [{ sourceKey: 'genshin:21970', quest: { id: 'archon-ch7-act5', part: '1' } }] },
    });
    expect(planNodeTick(built, state, 'g1', 'ev:genshin:21970', null)).toEqual({
      action: null,
      fanOutCount: 0,
      requiresConfirm: false,
      toastText: 'Done via Hour of Ruin',
    });
    expect(planNodeTick(built, state, 'g1', 'nope', 'done').action).toBeNull();
    expect(planNodeTick(built, state, 'g1', 'lane:story', 'done').action).toBeNull();
    expect(planNodeTick(built, state, 'g1', 'archon-ch7-act5|1', 'done').action).toBeNull();
  });
});

describe('nextUnlockedStoryLeaves (Today)', () => {
  const pools = new Set(['Agent Trust & Hangouts', 'Hollow Deep Dive (no area listed)', 'Companion Stories']);

  it.each([
    ['genshin', 2],
    ['hsr', 1],
    ['zzz', 1],
    ['wuwa', 1],
  ] as const)('pulls one next part per requires-chained main line for %s', (game, lines) => {
    const leaves = nextUnlockedStoryLeaves(catalogs[game], [], 'g1');
    expect(leaves).toHaveLength(lines);
    for (const leaf of leaves) {
      const quest = catalogs[game].find((item) => item.id === leaf.questId)!;
      expect(quest.kind).toBe('main');
      expect(quest.requires).toEqual([]);
      expect(leaf.reason).toBe('chain');
      expect(pools.has(leaf.series ?? '')).toBe(false);
    }
  });

  it('moves along the line as parts and quests are marked, and stops at a locked quest', () => {
    const catalog = catalogs.genshin;
    const first = nextUnlockedStoryLeaves(catalog, [mark('archon-prologue-act1|1', 'done')], 'g1')[0]!;
    expect(first.ref).toBe('archon-prologue-act1|2');
    const second = nextUnlockedStoryLeaves(catalog, [mark('archon-prologue-act1', 'skipped')], 'g1')[0]!;
    expect(second.questId).toBe('archon-prologue-act2');
    const welkin = catalog.filter((quest) => quest.kind === 'main' && quest.series !== 'Chapter VII');
    const allDone = welkin.map((quest) => mark(quest.id, 'done'));
    const ch7 = nextUnlockedStoryLeaves(catalog, allDone, 'g1');
    expect(ch7.map((leaf) => leaf.ref)).toEqual(['archon-ch7-act1|1']);
  });

  it('adds parts linked to a running timed event and pinned parts, never other pools', () => {
    const leaves = nextUnlockedStoryLeaves(catalogs.zzz, [], 'g1', {
      now: NOW,
      pinnedRefs: ['trust-alexandrina-sebastiane'],
      activeFeedEvents: [
        { sourceKey: 'zzz:x', quest: { id: 'ch1-cats-lost-and-found', part: '2' }, start: NOW - DAY, end: NOW + DAY },
        { sourceKey: 'zzz:ended', quest: { id: 'prologue-intermission' }, end: NOW - 1 },
      ],
    });
    expect(leaves.map((leaf) => [leaf.ref, leaf.reason, leaf.deadline])).toEqual([
      ['ch0-business-strangeness-justness|1', 'chain', undefined],
      ['ch1-cats-lost-and-found|2', 'deadline', NOW + DAY],
      ['trust-alexandrina-sebastiane|1', 'pinned', undefined],
    ]);
    const genshin = nextUnlockedStoryLeaves(catalogs.genshin, [], 'g1', {
      now: NOW,
      activeFeedEvents: [{ sourceKey: 'genshin:21970', quest: { id: 'archon-ch7-act5', part: '1' }, end: NOW + DAY }],
    });
    expect(genshin.map((leaf) => leaf.ref)).toContain('archon-ch7-act5|1');
  });

  it('honours a covering series mark', () => {
    const leaves = nextUnlockedStoryLeaves(catalogs.zzz, [mark(seriesRef('Season 1'), 'done')], 'g1');
    expect(leaves[0]!.series).toBe('Season 2');
  });
});

describe('Stage 2B: locks, related, new this patch and provenance', () => {
  it('locks a catalog quest behind its unfinished prerequisite, and unlocks it once that is done', () => {
    const locked = tree();
    const act2 = locked.nodesByRef.get('archon-prologue-act2')!;
    expect(act2.requires).toEqual(['archon-prologue-act1']);
    expect(act2.lockedBy).toEqual([
      { ref: 'archon-prologue-act1', title: locked.nodesByRef.get('archon-prologue-act1')!.title },
    ]);
    const open = tree({ state: { questMarks: [mark('archon-prologue-act1', 'done')] } });
    expect(open.nodesByRef.get('archon-prologue-act2')!.lockedBy).toBeUndefined();
    // A quest already finished (or covered) shows no lock.
    const done = tree({ state: { questMarks: [mark('archon-prologue-act2', 'done')] } });
    expect(done.nodesByRef.get('archon-prologue-act2')!.lockedBy).toBeUndefined();
  });

  it('links a feed event and its quest part both ways without duplicating rows', () => {
    const feed = { events: [{ sourceKey: 'genshin:21970', quest: { id: 'archon-ch7-act5', part: '1' } }] };
    const built = tree({
      state: { events: [event({ id: 'e1', name: 'Act V event', sourceKey: 'genshin:21970' })] },
      feed,
    });
    const eventNode = built.nodesByRef.get('ev:genshin:21970')!;
    const part = built.nodesByRef.get('archon-ch7-act5|1')!;
    expect(eventNode.related).toEqual([{ ref: part.ref, title: part.title, kind: 'quest' }]);
    expect(part.related).toEqual([{ ref: eventNode.ref, title: 'Act V event', kind: 'event' }]);
    const rows = flattenVisibleTree(built, { expanded: new Set(), lane: 'events' }).rows;
    expect(rows.filter((row) => row.ref === 'ev:genshin:21970')).toHaveLength(1);
    expect(rows.find((row) => row.ref === 'ev:genshin:21970')?.related).toHaveLength(1);
  });

  it('filters to events running now and quests of the latest version', () => {
    const built = tree({
      state: {
        events: [
          event({ id: 'live', name: 'Live event' }),
          event({ id: 'later', name: 'Later event', start: NOW + DAY, end: NOW + 9 * DAY }),
        ],
      },
    });
    expect(built.latestVersion).toBe(latestCatalogVersion(catalogs.genshin));
    const rows = flattenVisibleTree(built, { expanded: new Set(), newOnly: true, now: NOW }).rows;
    const titles = rows.map((row) => row.title);
    expect(titles).toContain('Live event');
    expect(titles).not.toContain('Later event');
    const quests = rows.filter((row) => row.kind === 'quest');
    expect(quests.length).toBeGreaterThan(0);
    for (const row of quests) expect(built.nodesByRef.get(row.ref)!.version).toBe(built.latestVersion);
    expect(compareVersions('4.10', '4.9')).toBeGreaterThan(0);
  });

  it('carries when and where a mark was written', () => {
    const built = tree({
      state: {
        questMarks: [
          mark('archon-prologue-act1', 'done', {
            updatedAt: NOW - 60_000,
            hlc: { wall: NOW - 60_000, counter: 0, device: 'pixel' },
          }),
        ],
      },
    });
    const node = built.nodesByRef.get('archon-prologue-act1')!;
    expect(node).toMatchObject({ markedAt: NOW - 60_000, markedDevice: 'pixel' });
    const row = flattenVisibleTree(built, { expanded: new Set(['ser:mondstadt']), lane: 'story' }).rows.find(
      (item) => item.ref === 'archon-prologue-act1',
    );
    if (row) expect(row.markedDevice).toBe('pixel');
  });
});

describe('Stage 3A: bulk catch-up', () => {
  const q = (id: string, over: Partial<CatalogQuest> = {}): CatalogQuest => ({
    id,
    kind: 'main',
    title: id.toUpperCase(),
    characters: [],
    requires: [],
    parts: [
      { id: '1', title: `${id} 1`, characters: [] },
      { id: '2', title: `${id} 2`, characters: [] },
    ],
    ...over,
  });
  const tiny: CatalogQuest[] = [
    q('a', { version: '1.0', series: 'Ch1', region: 'North' }),
    q('b', { version: '1.1', series: 'Ch1', region: 'North', requires: ['a'] }),
    q('c', { version: '1.10', series: 'Ch2', region: 'South', requires: ['b', 'd'] }),
    q('d', { version: '1.2', series: 'Ch2', region: 'South', requires: ['c'] }),
    q('e', { version: '2.0', series: 'Ch2', requires: ['c', 'ghost'] }),
    q('w', { kind: 'world', version: null, series: 'Side', region: 'North' }),
    q('x', { kind: 'world', version: 'beta', series: 'Side' }),
  ];
  const apply = (action: NonNullable<ReturnType<typeof planRequiresClosure>['action']>, marks: QuestMark[] = []) =>
    applyAction(makeState({ questMarks: marks }), action, { via: 'bulk', now: NOW, makeId: () => 'x' }).state
      .questMarks;

  it('follows requires transitively, cycle-safe, in catalog order, skipping finished quests', () => {
    const plan = planRequiresClosure(tiny, [mark('b|1', 'done'), mark('b|2', 'skipped')], 'g1', 'e');
    // e → c → b → a, and c ↔ d cycle; b is finished by its parts, `ghost` is not in the catalog.
    expect(plan.missing).toEqual([
      { id: 'a', title: 'A', version: '1.0' },
      { id: 'c', title: 'C', version: '1.10' },
      { id: 'd', title: 'D', version: '1.2' },
    ]);
    expect(plan.action).toEqual({
      kind: 'track.markMany',
      gameId: 'g1',
      marks: [
        { ref: 'a', state: 'done' },
        { ref: 'c', state: 'done' },
        { ref: 'd', state: 'done' },
      ],
    });
    // The quest itself is never part of its own closure, even through a cycle.
    expect(planRequiresClosure(tiny, [], 'g1', 'c').missing.map((item) => item.id)).toEqual(['a', 'b', 'd']);
    expect(planRequiresClosure(tiny, [], 'g1', 'c', { includeSelf: true }).missing.map((item) => item.id)).toEqual([
      'a',
      'b',
      'c',
      'd',
    ]);
  });

  it('plans nothing for a quest with no unfinished prerequisites or not in the catalog', () => {
    expect(planRequiresClosure(tiny, [], 'g1', 'a')).toEqual({ missing: [], action: null });
    expect(planRequiresClosure(tiny, [], 'g1', 'nope')).toEqual({ missing: [], action: null });
    // A series mark covers its quests; another game's marks do not.
    const covered = [mark(seriesRef('Ch1'), 'done'), { ...mark('d', 'done'), gameId: 'g2', id: 'g2|d' }];
    expect(planRequiresClosure(tiny, covered, 'g1', 'e').missing.map((item) => item.id)).toEqual(['c', 'd']);
    // A deleted mark is not a finish.
    expect(planRequiresClosure(tiny, [mark('a', 'done', { deleted: true })], 'g1', 'b').missing).toHaveLength(1);
  });

  it('writes one quest-level done mark per missing prerequisite', () => {
    const plan = planRequiresClosure(tiny, [], 'g1', 'e');
    const marks = apply(plan.action!);
    expect(marks.map((row) => row.id).sort()).toEqual(['g1|a', 'g1|b', 'g1|c', 'g1|d']);
    expect(marks.every((row) => row.state === 'done' && row.partId == null)).toBe(true);
  });

  it('marks everything before a version numerically, and never unversioned quests', () => {
    const plan = planCatchUpBeforeVersion(tiny, [mark('a', 'skipped')], 'g1', '1.10');
    // 1.1 and 1.2 sort before 1.10; `a` is finished; null and "beta" are never guessed.
    expect(plan.quests).toEqual([
      { id: 'b', title: 'B', version: '1.1' },
      { id: 'd', title: 'D', version: '1.2' },
    ]);
    expect(plan.action).toMatchObject({ kind: 'track.markMany', marks: [{ ref: 'b' }, { ref: 'd' }] });
    expect(planCatchUpBeforeVersion(tiny, [], 'g1', '1.0')).toEqual({ quests: [], action: null });
    expect(planCatchUpBeforeVersion(tiny, [], 'g1', 'latest')).toEqual({ quests: [], action: null });
  });

  it('marks before a version on the real catalogs with one mark per quest', () => {
    for (const game of GAMES) {
      const catalog = catalogs[game];
      const versions = catalogVersions(catalog);
      const cut = versions[Math.floor(versions.length / 2)]!;
      const plan = planCatchUpBeforeVersion(catalog, [], 'g1', cut);
      const expected = catalog.filter((quest) => quest.version != null && compareVersions(quest.version, cut) < 0);
      expect(plan.quests.map((item) => item.id)).toEqual(expected.map((quest) => quest.id));
      if (plan.action?.kind === 'track.markMany') expect(plan.action.marks).toHaveLength(expected.length);
    }
  });

  it('marks a whole series or region', () => {
    expect(planCatchUpByGroup(tiny, [], 'g1', { series: 'Ch2' }).quests.map((item) => item.id)).toEqual([
      'c',
      'd',
      'e',
    ]);
    expect(planCatchUpByGroup(tiny, [mark('a', 'done')], 'g1', { region: 'North' }).quests).toEqual([
      { id: 'b', title: 'B' },
      { id: 'w', title: 'W' },
    ]);
    expect(planCatchUpByGroup(tiny, [], 'g1', { series: 'Ch2', region: 'South' }).quests).toHaveLength(2);
    expect(planCatchUpByGroup(tiny, [], 'g1', {})).toEqual({ quests: [], action: null });
    expect(planCatchUpByGroup(tiny, [], 'g1', { region: 'Nowhere' }).action).toBeNull();
  });

  it('lists versions numerically, regions alphabetically and series in catalog order', () => {
    expect(catalogVersions(tiny)).toEqual(['1.0', '1.1', '1.2', '1.10', '2.0']);
    expect(catalogRegions(tiny)).toEqual(['North', 'South']);
    expect(catalogSeries(tiny)).toEqual(['Ch1', 'Ch2', 'Side']);
    const genshin = catalogVersions(catalogs.genshin);
    expect(genshin[0]).toBe('1.0');
    expect(genshin.at(-1)).toBe(latestCatalogVersion(catalogs.genshin));
    expect(catalogRegions(catalogs.genshin)).toContain('Mondstadt');
    expect(catalogRegions(catalogs.genshin)).not.toContain('');
  });

  it('knows whether any story mark exists for the game', () => {
    expect(storyHasAnyMark(tiny, [], 'g1')).toBe(false);
    expect(storyHasAnyMark(tiny, [mark('b|1', 'partial')], 'g1')).toBe(true);
    expect(storyHasAnyMark(tiny, [mark(seriesRef('Ch2'), 'done')], 'g1')).toBe(true);
    expect(storyHasAnyMark(tiny, [mark('a', 'done', { deleted: true })], 'g1')).toBe(false);
    expect(storyHasAnyMark(tiny, [{ ...mark('a', 'done'), gameId: 'g2', id: 'g2|a' }], 'g1')).toBe(false);
    // Event and custom marks are not the story.
    expect(storyHasAnyMark(tiny, [mark('ev:genshin:1', 'done'), mark('my:c1', 'done')], 'g1')).toBe(false);
  });
});

describe('Stage 3A: Tier A missables on Today', () => {
  it('carries the link index missable count on a leaf, and leaves it out when zero', () => {
    const catalog = catalogs.genshin;
    const first = nextUnlockedStoryLeaves(catalog, [], 'g1')[0]!;
    expect(first.missableCount).toBeUndefined();
    const withIndex = nextUnlockedStoryLeaves(catalog, [], 'g1', { linkIndex: { q: { [first.questId]: [3, 2] } } });
    expect(withIndex.find((leaf) => leaf.ref === first.ref)?.missableCount).toBe(2);
    const zero = nextUnlockedStoryLeaves(catalog, [], 'g1', { linkIndex: { q: { [first.questId]: [3, 0] } } });
    expect(zero.find((leaf) => leaf.ref === first.ref)).not.toHaveProperty('missableCount');
    expect(nextUnlockedStoryLeaves(catalog, [], 'g1', { linkIndex: null })[0]).toEqual(first);
  });
});
