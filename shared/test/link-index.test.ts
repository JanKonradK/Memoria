import { describe, expect, it } from 'vitest';
import { buildLinkIndex, LinkIndexSchema } from '../src/link-index';

const quests = [
  { id: 'archon-ch7-act5', parts: [{ id: '1', title: 'Hour of Ruin', characters: [] }] },
  { id: 'archon-ch7-act6', parts: [{ id: '1', title: 'A Yesterday Sent From Beyond', characters: [] }] },
];

describe('buildLinkIndex', () => {
  it('links feed events of one game to quests and parts, deterministically', () => {
    const events = [
      { game: 'genshin', sourceKey: 'genshin:2', quest: { id: 'archon-ch7-act6' } },
      { game: 'genshin', sourceKey: 'genshin:1', quest: { id: 'archon-ch7-act5', part: '1' } },
      { game: 'genshin', sourceKey: 'genshin:3' },
      { game: 'hsr', sourceKey: 'hsr:1', quest: { id: 'archon-ch7-act5' } },
    ];
    const { index, missing } = buildLinkIndex('genshin', 'rev', events, quests);
    expect(missing).toEqual([]);
    expect(index).toEqual({
      v: 1,
      r: 'rev',
      q: {},
      f: {},
      e: { 'genshin:1': 'archon-ch7-act5|1', 'genshin:2': 'archon-ch7-act6' },
    });
    expect(JSON.stringify(buildLinkIndex('genshin', 'rev', [...events].reverse(), quests).index)).toBe(
      JSON.stringify(index),
    );
    expect(LinkIndexSchema.parse(index)).toEqual(index);
  });

  it('reports links to quests or parts the catalog lacks instead of keeping them', () => {
    const events = [
      { game: 'genshin', sourceKey: 'a', quest: { id: 'not-in-catalog' } },
      { game: 'genshin', sourceKey: 'b', quest: { id: 'archon-ch7-act5', part: '9' } },
    ];
    const { index, missing } = buildLinkIndex('genshin', 'rev', events, quests);
    expect(missing).toEqual(['a', 'b']);
    expect(index.e).toEqual({});
  });

  it('rejects malformed indexes', () => {
    expect(LinkIndexSchema.safeParse({ v: 2, r: 'x', q: {}, f: {}, e: {} }).success).toBe(false);
    expect(LinkIndexSchema.safeParse({ v: 1, r: 'x', q: { 'Bad Id': [1, 0] }, f: {}, e: {} }).success).toBe(false);
    expect(LinkIndexSchema.safeParse({ v: 1, r: 'x', q: {}, f: { nofamily: [0, 0] }, e: {} }).success).toBe(false);
    expect(LinkIndexSchema.safeParse({ v: 1, r: 'x', q: {}, f: {}, e: { k: 'a|1|2' } }).success).toBe(false);
  });
});

describe('buildLinkIndex with achievements', () => {
  const achievements = [
    { id: '1', quest: 'archon-ch7-act5', grant: 'auto' as const, conf: 'data' as const },
    { id: '2', quest: 'archon-ch7-act5', part: '1', grant: 'action' as const, conf: 'curated' as const },
    {
      id: '3',
      quest: 'archon-ch7-act6',
      family: 'genshin:windtrace',
      grant: 'action' as const,
      conf: 'curated' as const,
    },
    { id: '4', family: 'genshin:windtrace', conf: 'data' as const },
    // Untrusted and unlinked entries are not counted.
    { id: '5', quest: 'archon-ch7-act6' },
    { id: '6' },
  ];

  it('counts trusted links per quest and family, Tier A missables second', () => {
    const { index, missing } = buildLinkIndex('genshin', 'rev', [], quests, { achievements, tierAFrom: '7.3' });
    expect(missing).toEqual([]);
    expect(index).toEqual({
      v: 1,
      r: 'rev',
      q: { 'archon-ch7-act5': [2, 1], 'archon-ch7-act6': [1, 1] },
      f: { 'genshin:windtrace': [2, 1] },
      e: {},
      tierAFrom: '7.3',
    });
    expect(LinkIndexSchema.parse(index)).toEqual(index);
    expect(
      JSON.stringify(
        buildLinkIndex('genshin', 'rev', [], quests, { achievements: [...achievements].reverse(), tierAFrom: '7.3' })
          .index,
      ),
    ).toBe(JSON.stringify(index));
  });

  it('reports achievement links to quests or parts the catalog lacks', () => {
    const { index, missing } = buildLinkIndex('genshin', 'rev', [], quests, {
      achievements: [
        { id: '7', quest: 'not-in-catalog', grant: 'auto', conf: 'data' },
        { id: '8', quest: 'archon-ch7-act5', part: '9', grant: 'auto', conf: 'data' },
      ],
    });
    expect(missing).toEqual(['ach:7', 'ach:8']);
    expect(index.q).toEqual({});
    expect('tierAFrom' in index).toBe(false);
  });

  it('keeps v1 indexes without tierAFrom valid and rejects a malformed one', () => {
    expect(LinkIndexSchema.safeParse({ v: 1, r: 'x', q: {}, f: {}, e: {} }).success).toBe(true);
    expect(LinkIndexSchema.safeParse({ v: 1, r: 'x', q: {}, f: {}, e: {}, tierAFrom: 'soon' }).success).toBe(false);
  });
});
