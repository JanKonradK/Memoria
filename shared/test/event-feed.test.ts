import { describe, expect, it } from 'vitest';
import { feedTreeIssues, PublicFeedEventSchema, RemoteEventFeedSchema, type PublicFeedEvent } from '../src/event-feed';

function row(over: Partial<PublicFeedEvent> = {}): PublicFeedEvent {
  return {
    game: 'genshin',
    name: 'Event',
    type: 'event',
    start: '2026-11-04 10:00',
    end: '2026-12-15 03:59',
    sourceKey: 'genshin:1',
    ...over,
  };
}

function feed(events: PublicFeedEvent[], extra: Record<string, unknown> = {}) {
  return {
    version: 2,
    generatedAt: '2026-12-06T00:00:00Z',
    seedUpdated: '2026-12-06',
    revision: 'r1',
    events,
    withdrawn: [],
    ...extra,
  };
}

function messages(input: unknown): string[] {
  const parsed = RemoteEventFeedSchema.safeParse(input);
  return parsed.success ? [] : parsed.error.issues.map((issue) => issue.message);
}

describe('feed v2 tree fields', () => {
  it('accepts a feed without any of them, as before', () => {
    expect(messages(feed([row()]))).toEqual([]);
  });

  it('accepts a well-formed tree and keeps every field', () => {
    const events = [
      row({ sourceKey: 'genshin:21969', flagship: true, family: 'genshin:grand-defense' }),
      row({ sourceKey: 'seed:genshin:7.2-frames', parent: 'genshin:21969' }),
      row({ sourceKey: 'genshin:21970', quest: { id: 'archon-ch7-act5', part: '1' } }),
      row({ sourceKey: 'seed:genshin:7.2-ley-line-overflow', passive: true }),
    ];
    const parsed = RemoteEventFeedSchema.parse(
      feed(events, { renamed: { 'seed:genshin:7.2-furina': 'genshin:22001' } }),
    );
    expect(parsed.events[0]).toMatchObject({ flagship: true, family: 'genshin:grand-defense' });
    expect(parsed.events[1]?.parent).toBe('genshin:21969');
    expect(parsed.events[2]?.quest).toEqual({ id: 'archon-ch7-act5', part: '1' });
    expect(parsed.events[3]?.passive).toBe(true);
    expect(parsed.renamed).toEqual({ 'seed:genshin:7.2-furina': 'genshin:22001' });
  });

  it('rejects malformed field values', () => {
    for (const bad of [
      { family: 'Genshin:Grand' },
      { family: 'genshin:' },
      { family: 'grand-defense' },
      { flagship: false },
      { passive: false },
      { quest: { id: 'Archon Act' } },
      { quest: { id: 'archon-ch7-act5', part: '' } },
      { parent: '' },
    ])
      expect(PublicFeedEventSchema.safeParse(row(bad as Partial<PublicFeedEvent>)).success, JSON.stringify(bad)).toBe(
        false,
      );
  });

  it('needs the parent to be an event of the same game', () => {
    expect(messages(feed([row({ sourceKey: 'a', parent: 'missing' })]))).toContain(
      'The parent is not an event of the same game.',
    );
    const crossGame = [row({ game: 'hsr', sourceKey: 'p' }), row({ sourceKey: 'c', parent: 'p' })];
    expect(messages(feed(crossGame))).toContain('The parent is not an event of the same game.');
  });

  it('rejects self-parents and loops', () => {
    expect(messages(feed([row({ sourceKey: 'a', parent: 'a' })]))).toContain('An event cannot be its own parent.');
    const loop = [
      row({ sourceKey: 'a', parent: 'b' }),
      row({ sourceKey: 'b', parent: 'c' }),
      row({ sourceKey: 'c', parent: 'a' }),
    ];
    expect(messages(feed(loop))).toContain('Event parents form a loop.');
  });

  it('keeps flagships as roots and passive events as rewardless leaves', () => {
    const flagChild = [row({ sourceKey: 'p' }), row({ sourceKey: 'c', parent: 'p', flagship: true })];
    expect(messages(feed(flagChild))).toContain('A flagship event cannot have a parent.');
    const passiveParent = [row({ sourceKey: 'p', passive: true }), row({ sourceKey: 'c', parent: 'p' })];
    expect(messages(feed(passiveParent))).toContain('A passive event cannot be a parent.');
    expect(messages(feed([row({ passive: true, reward: 60 })]))).toContain(
      'A passive event cannot carry a reward to claim.',
    );
  });

  it('rejects chained or no-op renames and caps their number', () => {
    expect(messages(feed([row()], { renamed: { a: 'b', b: 'c' } }))).toContain(
      'Renames cannot chain; point the old key at the final one.',
    );
    expect(messages(feed([row()], { renamed: { a: 'a' } }))).toContain('A rename must change the key.');
    const many = Object.fromEntries(Array.from({ length: 501 }, (_, index) => [`old:${index}`, `new:${index}`]));
    expect(messages(feed([row()], { renamed: many }))).toContain('The calendar feed has too many renames.');
  });

  it('points each tree issue at the offending row', () => {
    const issues = feedTreeIssues({ events: [row({ sourceKey: 'ok' }), row({ sourceKey: 'x', parent: 'nope' })] });
    expect(issues).toEqual([
      { path: ['events', 1, 'parent'], message: 'The parent is not an event of the same game.' },
    ]);
  });
});
