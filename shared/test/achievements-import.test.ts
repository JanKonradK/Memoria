import { describe, expect, it } from 'vitest';
import {
  AchievementCatalogSchema,
  CatalogAchievementSchema,
  TIER_A_FROM,
  TierACurationEntrySchema,
  TierAOverlaySchema,
  applyTierAOverlay,
  achievementCategory,
  achievementQuestCovered,
  compareVersions,
  effectiveAchievementStatus,
  isTierACovered,
  linkedAchievementsForQuest,
  type AchievementCatalog,
} from '../src/achievement-catalog';
import {
  compareAchievementIds,
  detectAndParseAchievementImport,
  parseGenericAchievementImport,
  parsePaimonMoe,
  parsePomMoe,
  parseStarDb,
  parseUiaf,
  parseWuwaTracker,
  planAchievementImport,
} from '../src/achievement-import';
import { applyAction, type ActionContext } from '../src/actions';
import { achievementState } from '../src/achievements';
import { catalogLine, questMarkId, questMarkIndex, type CatalogQuest } from '../src/quests';
import type { AchievementLedger, QuestMark } from '../src/types';
import { makeState } from './helpers';

const ctx = (over: Partial<ActionContext> = {}): ActionContext => ({
  via: 'import',
  now: 1_000_000,
  makeId: () => 'id',
  device: 'dev',
  ...over,
});

const CATALOG: AchievementCatalog = {
  game: 'genshin',
  reviewed: '2026-12-06',
  tierAFrom: '7.3',
  categories: ['Wonders of the World', 'Archon Quest'],
  achievements: [
    { id: '80091', title: 'Tales of Monstrous Madness', cat: 0, ver: '2.0', reward: 5 },
    {
      id: '84001',
      title: 'Outlander',
      cat: 1,
      ver: '1.0',
      reward: 10,
      quest: 'archon-ch1-act1',
      grant: 'auto',
      conf: 'data',
    },
    {
      id: '84002',
      title: 'Act Two',
      cat: 1,
      ver: '1.0',
      quest: 'archon-ch1-act2',
      part: '2',
      grant: 'auto',
      conf: 'curated',
    },
    {
      id: '84003',
      title: 'A Missable',
      cat: 1,
      ver: '7.3',
      quest: 'archon-ch1-act1',
      grant: 'action',
      conf: 'curated',
    },
    { id: '84004', title: 'Named Only', cat: 'Loose Category', ver: null },
  ],
};

const QUESTS: CatalogQuest[] = [
  {
    id: 'archon-ch1-act1',
    kind: 'main',
    title: 'Act One',
    characters: [],
    requires: [],
    parts: [
      { id: '1', title: 'Part one', characters: [] },
      { id: '2', title: 'Part two', characters: [] },
    ],
  },
  {
    id: 'archon-ch1-act2',
    kind: 'main',
    title: 'Act Two',
    characters: [],
    requires: [],
    parts: [
      { id: '1', title: 'Opening', characters: [] },
      { id: '2', title: 'Finale', characters: [] },
    ],
  },
];

const ledger = (entries: AchievementLedger['e'], over: Partial<AchievementLedger> = {}): AchievementLedger => ({
  id: 'ach:g',
  gameId: 'g',
  e: entries,
  updatedAt: 1,
  ...over,
});

const questMark = (questId: string, partId?: string, state: QuestMark['state'] = 'done'): QuestMark => ({
  id: questMarkId('g', questId, partId),
  gameId: 'g',
  questId,
  ...(partId != null ? { partId } : {}),
  state,
  updatedAt: 1,
});

describe('versions', () => {
  it('compares numerically, segment by segment', () => {
    expect(compareVersions('4.10', '4.9')).toBeGreaterThan(0);
    expect(compareVersions('4.0', '4')).toBe(0);
    expect(compareVersions('1.6', '2.0')).toBeLessThan(0);
  });

  it('covers a version only from Tier A onward, never an unknown one', () => {
    expect(TIER_A_FROM).toEqual({ genshin: '7.3', hsr: '4.8', zzz: '3.4', wuwa: '3.9' });
    expect(isTierACovered('7.3', '7.3')).toBe(true);
    expect(isTierACovered('7.10', '7.3')).toBe(true);
    expect(isTierACovered('7.2', '7.3')).toBe(false);
    expect(isTierACovered(null, '7.3')).toBe(false);
    expect(isTierACovered(undefined, '7.3')).toBe(false);
    expect(isTierACovered('Luna I', '7.3')).toBe(false);
  });
});

describe('catalog schema', () => {
  it('accepts the compact catalog and resolves categories', () => {
    expect(AchievementCatalogSchema.parse(CATALOG)).toEqual(CATALOG);
    expect(achievementCategory(CATALOG, CATALOG.achievements[1]!)).toBe('Archon Quest');
    expect(achievementCategory(CATALOG, CATALOG.achievements[4]!)).toBe('Loose Category');
  });

  it('never ships a name-matched guess or a link without confidence', () => {
    const base = { id: '1', title: 'T', cat: 0 };
    expect(CatalogAchievementSchema.safeParse({ ...base, quest: 'q', conf: 'name' }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, quest: 'q' }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, part: '1', quest: undefined }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, grant: 'auto' }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, tip: 'x'.repeat(201) }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, hidden: false }).success).toBe(false);
    expect(CatalogAchievementSchema.safeParse({ ...base, id: 'has space' }).success).toBe(false);
  });

  it('rejects duplicate ids and category indexes past the list', () => {
    const dup = { ...CATALOG, achievements: [...CATALOG.achievements, CATALOG.achievements[0]!] };
    expect(AchievementCatalogSchema.safeParse(dup).success).toBe(false);
    const badCat = { ...CATALOG, achievements: [{ id: '9', title: 'X', cat: 5 }] };
    expect(AchievementCatalogSchema.safeParse(badCat).success).toBe(false);
  });
});

describe('quest links and derived status', () => {
  it('lists only trusted links, for a quest or one part', () => {
    const untrusted = [...CATALOG.achievements, { id: '9', title: 'X', cat: 0, quest: 'archon-ch1-act1' }];
    expect(linkedAchievementsForQuest(untrusted as never, 'archon-ch1-act1').map((ach) => ach.id)).toEqual([
      '84001',
      '84003',
    ]);
    expect(linkedAchievementsForQuest(CATALOG, 'archon-ch1-act2').map((ach) => ach.id)).toEqual(['84002']);
    expect(linkedAchievementsForQuest(CATALOG, 'archon-ch1-act2', '1')).toEqual([]);
    expect(linkedAchievementsForQuest(CATALOG, 'archon-ch1-act2', '2').map((ach) => ach.id)).toEqual(['84002']);
  });

  it('covers a quest by its own done mark or every part done; a skip never covers', () => {
    const line = catalogLine(QUESTS[0]!);
    const ach = CATALOG.achievements[1]!;
    const covered = (marks: QuestMark[]) => achievementQuestCovered(ach, 'g', questMarkIndex(marks, 'g'), line);
    expect(covered([])).toBe(false);
    expect(covered([questMark('archon-ch1-act1')])).toBe(true);
    expect(covered([questMark('archon-ch1-act1', undefined, 'skipped')])).toBe(false);
    expect(covered([questMark('archon-ch1-act1', '1')])).toBe(false);
    expect(covered([questMark('archon-ch1-act1', '1'), questMark('archon-ch1-act1', '2')])).toBe(true);
    const partAch = CATALOG.achievements[2]!;
    expect(achievementQuestCovered(partAch, 'g', questMarkIndex([questMark('archon-ch1-act2', '2')], 'g'))).toBe(true);
    expect(achievementQuestCovered(partAch, 'g', questMarkIndex([questMark('archon-ch1-act2', '1')], 'g'))).toBe(false);
  });

  it('derives done at read time for auto achievements only, and an own mark wins', () => {
    const [plain, auto, , missable] = CATALOG.achievements;
    const empty = makeState();
    expect(effectiveAchievementStatus(empty, 'g', auto!, true)).toEqual({ status: 'done', derived: 'quest' });
    expect(effectiveAchievementStatus(empty, 'g', auto!, false)).toEqual({ status: null });
    expect(effectiveAchievementStatus(empty, 'g', missable!, true)).toEqual({ status: null });
    expect(effectiveAchievementStatus(empty, 'g', plain!, true)).toEqual({ status: null });
    const skipped = makeState({ achievementLedgers: [ledger({ '84001': [2, 5, 0, 'dev'] })] });
    expect(effectiveAchievementStatus(skipped, 'g', auto!, true)).toEqual({ status: 'skipped' });
    const cleared = makeState({ achievementLedgers: [ledger({ '84001': [0, 5, 0, 'dev'] })] });
    expect(effectiveAchievementStatus(cleared, 'g', auto!, true)).toEqual({ status: 'done', derived: 'quest' });
    // Reading never writes.
    expect(cleared.achievementLedgers[0]!.e).toEqual({ '84001': [0, 5, 0, 'dev'] });
  });
});

describe('UIAF', () => {
  it('reads v1.1 statuses: 2 and 3 are finished, 0 and 1 are not', () => {
    const file = {
      info: { uiaf_version: 'v1.1', export_app: 'Snap' },
      list: [
        { id: 84001, timestamp: 1, current: 1, status: 2 },
        { id: 84002, timestamp: 1, current: 1, status: 3 },
        { id: 84003, timestamp: 0, current: 0, status: 1 },
        { id: 84004, timestamp: 0, current: 0, status: 0 },
      ],
    };
    expect(parseUiaf(file)).toEqual({ ids: ['84001', '84002'], totalRows: 4 });
  });

  it('reads v1.0 lists without status as finished, ids deduplicated in order', () => {
    const file = { info: { uiaf_version: 'v1.0' }, list: [{ id: 900 }, { id: '80091' }, { id: 900 }] };
    expect(parseUiaf(file)).toEqual({ ids: ['900', '80091'], totalRows: 3 });
  });

  it('refuses rows without an id and unknown statuses', () => {
    expect(() => parseUiaf({ info: {}, list: [{ status: 2 }] })).toThrow(/row 1 has no achievement id/);
    expect(() => parseUiaf({ info: {}, list: [{ id: 1, status: 7 }] })).toThrow(/unknown status/);
    expect(() => parseUiaf({ list: [] })).toThrow(/not a UIAF/);
  });
});

describe('Paimon.moe', () => {
  it('reads true entries under either key', () => {
    const file = { achievement: { 0: { 80091: true, 80092: false }, 3: { 84001: true } } };
    expect(parsePaimonMoe(file)).toEqual({ ids: ['80091', '84001'], totalRows: 3 });
    expect(parsePaimonMoe({ achievements: { 1: { 5: true } } })).toEqual({ ids: ['5'], totalRows: 1 });
  });

  it('refuses entries that are neither done nor open', () => {
    expect(() => parsePaimonMoe({ achievement: { 0: { 1: 'yes' } } })).toThrow(/neither done nor open/);
    expect(() => parsePaimonMoe({ achievement: { 0: [1, 2] } })).toThrow(/not a list/);
  });
});

describe('generic JSON and CSV', () => {
  it('reads id lists in three JSON shapes', () => {
    expect(parseGenericAchievementImport({ game: 'genshin', ids: [84001, '80091'] }, 'genshin')).toEqual({
      sourceFormat: 'generic-json',
      game: 'genshin',
      ids: ['80091', '84001'],
      totalRows: 2,
    });
    expect(parseGenericAchievementImport(['3', 2], 'hsr').ids).toEqual(['2', '3']);
    expect(parseGenericAchievementImport({ achievements: [7] }, 'zzz').ids).toEqual(['7']);
  });

  it('refuses another game, an unknown game and values that are not ids', () => {
    expect(() => parseGenericAchievementImport({ game: 'hsr', ids: [] }, 'genshin')).toThrow(/for hsr, not genshin/);
    expect(() => parseGenericAchievementImport({ game: 'osu', ids: [] }, 'genshin')).toThrow(/names the game "osu"/);
    expect(() => parseGenericAchievementImport([1.5], 'genshin')).toThrow(/entry 1 is not an achievement id/);
    expect(() => parseGenericAchievementImport([{ id: 1 }], 'genshin')).toThrow(/not an achievement id/);
    expect(() => parseGenericAchievementImport({ nothing: true }, 'genshin')).toThrow(/no list of achievement ids/);
  });

  it('reads CSV with a header, a status or done column, quotes, and one id per line', () => {
    const csv = 'Achievement ID,Name,Status\n84001,"Outlander, the first",done\n84002,Act Two,unfinished\n84003,X,3\n';
    expect(parseGenericAchievementImport(csv, 'genshin')).toEqual({
      sourceFormat: 'csv',
      game: 'genshin',
      ids: ['84001', '84003'],
      totalRows: 3,
    });
    expect(parseGenericAchievementImport('id;done\n1;yes\n2;0\n', 'genshin').ids).toEqual(['1']);
    expect(parseGenericAchievementImport('id\n5\n4\n\n', 'genshin').ids).toEqual(['4', '5']);
    expect(parseGenericAchievementImport('84001\r\n80091\r\n', 'genshin').ids).toEqual(['80091', '84001']);
  });

  it('refuses CSV it cannot read exactly', () => {
    expect(() => parseGenericAchievementImport('1,2\n3,4', 'genshin')).toThrow(/needs a header row/);
    expect(() => parseGenericAchievementImport('id,status\n1,maybe', 'genshin')).toThrow(/Line 2 has a status/);
    expect(() => parseGenericAchievementImport('id,done\n1,perhaps', 'genshin')).toThrow(/Line 2 is neither/);
    expect(() => parseGenericAchievementImport('id\n \nnot an id', 'genshin')).toThrow(/Line 2 has no achievement id/);
  });
});

describe('detectAndParseAchievementImport', () => {
  it('tells the formats apart', () => {
    const uiaf = JSON.stringify({ info: { uiaf_version: 'v1.1' }, list: [{ id: 1, status: 2 }] });
    expect(detectAndParseAchievementImport(uiaf, 'genshin').sourceFormat).toBe('uiaf');
    expect(detectAndParseAchievementImport('\uFEFF{"achievement":{"0":{"1":true}}}', 'genshin').sourceFormat).toBe(
      'paimon-moe',
    );
    expect(detectAndParseAchievementImport('{"ids":[1]}', 'hsr')).toMatchObject({
      sourceFormat: 'generic-json',
      game: 'hsr',
    });
    expect(detectAndParseAchievementImport('[1,2]', 'wuwa').sourceFormat).toBe('generic-json');
    expect(detectAndParseAchievementImport('id\n1', 'zzz').sourceFormat).toBe('csv');
  });

  it('explains what is wrong with a file', () => {
    expect(() => detectAndParseAchievementImport('  ', 'genshin')).toThrow('This file is empty.');
    expect(() => detectAndParseAchievementImport('{oops', 'genshin')).toThrow('This file is not valid JSON.');
    expect(() => detectAndParseAchievementImport('{"x":1}', 'genshin')).toThrow(/no list of achievement ids/);
    expect(() => detectAndParseAchievementImport('[1]', 'osu' as never)).toThrow(/cover Genshin, HSR, ZZZ and WuWa/);
  });

  it('sorts ids numerically', () => {
    expect(['10', '9', 'b', 'a', '100'].sort(compareAchievementIds)).toEqual(['9', '10', '100', 'a', 'b']);
  });
});

describe('StarDB', () => {
  it('reads the section of the chosen game, at the top or under user', () => {
    const file = {
      hsr: { achievements: [4010101, '4010102', { id: 4010103, completed: false }] },
      zzz: { achievements: [{ id: 1001001 }] },
      gi: { achievements: [84001] },
    };
    expect(parseStarDb(file, 'hsr')).toEqual({ ids: ['4010101', '4010102'], totalRows: 3 });
    expect(parseStarDb(file, 'zzz').ids).toEqual(['1001001']);
    expect(parseStarDb(file, 'genshin').ids).toEqual(['84001']);
    expect(parseStarDb({ user: { username: 'x', wuwa: { achievements: [7] } } }, 'wuwa').ids).toEqual(['7']);
  });

  it('reads a single-game list of ids or rows', () => {
    expect(
      parseStarDb({ user: { username: 'x' }, achievements: [5, { id: '6', completed: true }, { id: 9 }] }, 'hsr'),
    ).toEqual({ ids: ['5', '6', '9'], totalRows: 3 });
  });

  it('refuses a missing section, bad ids and unclear completion', () => {
    expect(() => parseStarDb({ hsr: { achievements: [] } }, 'zzz')).toThrow(/no zzz achievements/);
    expect(() => parseStarDb({ achievements: [{ name: 'x' }] }, 'hsr')).toThrow(/entry 1 is not an achievement id/);
    expect(() => parseStarDb({ achievements: [{ id: 1, completed: 'yes' }] }, 'hsr')).toThrow(/neither done nor open/);
    expect(() => parseStarDb({ nothing: 1 }, 'hsr')).toThrow(/not a StarDB export/);
  });
});

describe('Pom.moe', () => {
  it('reads a flat done map under each key it uses', () => {
    expect(parsePomMoe({ achievements: { 4010101: true, 4010102: false } })).toEqual({
      ids: ['4010101'],
      totalRows: 2,
    });
    expect(parsePomMoe({ achievement: { 5: true } }).ids).toEqual(['5']);
    expect(parsePomMoe({ data: { achievements: { 6: true, 7: true } } }).ids).toEqual(['6', '7']);
  });

  it("refuses Paimon.moe's per-category maps and non-boolean entries", () => {
    expect(() => parsePomMoe({ achievement: { 0: { 1: true } } })).toThrow(/not a Pom.moe export/);
    expect(() => parsePomMoe({ achievements: { 1: true, 2: 'yes' } })).toThrow(/not a Pom.moe export/);
  });
});

describe('WuWa Tracker', () => {
  it('reads maps and lists under each key it uses', () => {
    expect(parseWuwaTracker({ achievements: { 200001: true, 200002: false } })).toEqual({
      ids: ['200001'],
      totalRows: 2,
    });
    expect(parseWuwaTracker({ completedAchievements: [200003, '200001'] }).ids).toEqual(['200001', '200003']);
    expect(parseWuwaTracker({ data: { achievements: [1] } }).ids).toEqual(['1']);
    expect(parseWuwaTracker({ completedAchievements: { 2: true } }).ids).toEqual(['2']);
  });

  it('refuses what it cannot read exactly', () => {
    expect(() => parseWuwaTracker({ completedAchievements: [1.5] })).toThrow(/entry 1 is not an achievement id/);
    expect(() => parseWuwaTracker({ achievements: { 1: 'done' } })).toThrow(/not a WuWa Tracker export/);
    expect(() => parseWuwaTracker([])).toThrow(/not a WuWa Tracker export/);
  });
});

describe('detecting per-site exports', () => {
  const detect = (value: unknown, game: Parameters<typeof detectAndParseAchievementImport>[1]) =>
    detectAndParseAchievementImport(JSON.stringify(value), game);

  it('tells StarDB, Pom.moe and WuWa Tracker apart from Paimon.moe and generic lists', () => {
    expect(detect({ hsr: { achievements: [1] }, zzz: { achievements: [2] } }, 'zzz')).toMatchObject({
      sourceFormat: 'stardb',
      game: 'zzz',
      ids: ['2'],
    });
    expect(detect({ user: { username: 'x' }, achievements: [3] }, 'hsr').sourceFormat).toBe('stardb');
    expect(detect({ achievements: [{ id: 3, completed: true }] }, 'hsr').sourceFormat).toBe('stardb');
    expect(detect({ achievements: { 4: true } }, 'hsr')).toMatchObject({ sourceFormat: 'pom-moe', ids: ['4'] });
    expect(detect({ data: { achievements: { 4: true } } }, 'hsr').sourceFormat).toBe('pom-moe');
    expect(detect({ achievements: { 5: true } }, 'wuwa')).toMatchObject({ sourceFormat: 'wuwa-tracker', ids: ['5'] });
    expect(detect({ completedAchievements: [6] }, 'wuwa').sourceFormat).toBe('wuwa-tracker');
    expect(detect({ data: { achievements: [6] } }, 'wuwa').sourceFormat).toBe('wuwa-tracker');
    // The same shapes for another game are still read exactly, as plain JSON.
    expect(detect({ achievements: { 7: true } }, 'genshin')).toMatchObject({
      sourceFormat: 'generic-json',
      ids: ['7'],
    });
    expect(detect({ completedAchievements: [8] }, 'zzz').sourceFormat).toBe('generic-json');
    // Unchanged: Paimon.moe's nested maps and plain id lists.
    expect(detect({ achievement: { 0: { 1: true } } }, 'genshin').sourceFormat).toBe('paimon-moe');
    expect(detect({ achievements: {} }, 'genshin').sourceFormat).toBe('paimon-moe');
    expect(detect({ achievements: [9] }, 'wuwa').sourceFormat).toBe('generic-json');
  });

  it('refuses a file for another game', () => {
    expect(() => detect({ game: 'hsr', achievements: { 1: true } }, 'wuwa')).toThrow(/for hsr, not wuwa/);
  });
});

describe('Tier A overlay', () => {
  const empty = { v: 1, games: { genshin: [], hsr: [], zzz: [], wuwa: [] } };

  it('accepts an empty overlay and own-words tips up to 200 characters', () => {
    expect(TierAOverlaySchema.parse(empty)).toEqual(empty);
    const entry = { id: '84003', quest: 'archon-ch1-act1', part: '2', tip: 'Talk to the guard before leaving.' };
    expect(TierACurationEntrySchema.parse(entry)).toEqual(entry);
    expect(TierACurationEntrySchema.safeParse({ ...entry, tip: 'x'.repeat(201) }).success).toBe(false);
    expect(TierACurationEntrySchema.safeParse({ ...entry, tip: ' ' }).success).toBe(false);
    expect(TierACurationEntrySchema.safeParse({ ...entry, grant: 'action' }).success).toBe(false);
  });

  it('refuses a missing game, an unknown version and duplicate ids', () => {
    expect(TierAOverlaySchema.safeParse({ v: 1, games: { genshin: [] } }).success).toBe(false);
    expect(TierAOverlaySchema.safeParse({ ...empty, v: 2 }).success).toBe(false);
    const twice = { id: '1', quest: 'a', tip: 'x' };
    expect(TierAOverlaySchema.safeParse({ v: 1, games: { ...empty.games, hsr: [twice, twice] } }).success).toBe(false);
  });

  it('merges a curated entry as an action-granted missable with its tip', () => {
    const { achievements, problems } = applyTierAOverlay(
      'genshin',
      CATALOG.achievements,
      [{ id: '84003', quest: 'archon-ch1-act2', part: '1', tip: 'Pick the second answer.' }],
      QUESTS,
      TIER_A_FROM.genshin,
    );
    expect(problems).toEqual([]);
    expect(achievements.find((ach) => ach.id === '84003')).toEqual({
      id: '84003',
      title: 'A Missable',
      cat: 1,
      ver: '7.3',
      quest: 'archon-ch1-act2',
      part: '1',
      grant: 'action',
      conf: 'curated',
      tip: 'Pick the second answer.',
    });
    expect(achievements.filter((ach) => ach.id !== '84003')).toEqual(
      CATALOG.achievements.filter((ach) => ach.id !== '84003'),
    );
    expect(AchievementCatalogSchema.safeParse({ ...CATALOG, achievements }).success).toBe(true);
  });

  it('refuses unknown ids, missing quests or parts, and versions outside the reviewed range', () => {
    const { problems } = applyTierAOverlay(
      'genshin',
      CATALOG.achievements,
      [
        { id: '99999', quest: 'archon-ch1-act1', tip: 'x' },
        { id: '84003', quest: 'archon-ch1-act1', part: '9', tip: 'x' },
        { id: '80091', quest: 'archon-ch1-act1', tip: 'x' },
        { id: '84004', quest: 'nowhere', tip: 'x' },
      ],
      QUESTS,
      '7.3',
    );
    expect(problems).toEqual([
      'genshin: Tier A entry 99999 is not in the catalog.',
      'genshin: Tier A entry 84003 links to archon-ch1-act1|9, which the quest catalog lacks.',
      'genshin: Tier A entry 84004 links to nowhere, which the quest catalog lacks.',
      'genshin: Tier A entry 80091 is from v2.0, before the reviewed range v7.3.',
      'genshin: Tier A entry 84004 has no known version, so it cannot be placed from v7.3.',
    ]);
  });
});

describe('planAchievementImport', () => {
  const parsed = (ids: string[]) => ({ sourceFormat: 'uiaf', game: 'genshin', ids, totalRows: ids.length }) as const;

  it('matches ids exactly, reports unknown ones sorted, and builds one action', () => {
    const state = makeState({ achievementLedgers: [ledger({ '80091': [1, 5, 0, 'dev'], '84001': [2, 5, 0, 'dev'] })] });
    const plan = planAchievementImport(
      'g',
      CATALOG,
      QUESTS,
      state,
      parsed(['84001', '80091', '999', '1000', '84004 ']),
    );
    expect(plan.matchedIds).toEqual(['80091', '84001']);
    expect(plan.alreadyDone).toEqual(['80091']);
    expect(plan.newlyDone).toEqual(['84001']);
    expect(plan.unknownIds).toEqual(['999', '1000', '84004 ']);
    expect(plan.action).toEqual({ kind: 'track.markMany', gameId: 'g', marks: [{ ref: 'ach:84001', state: 'done' }] });

    const applied = applyAction(state, plan.action!, ctx());
    expect(achievementState(applied.state, 'g', '84001')).toBe('done');
    expect(achievementState(applied.state, 'g', '999')).toBeNull();
    const undone = applyAction(applied.state, applied.undoAction!, ctx({ now: 2_000_000 }));
    expect(achievementState(undone.state, 'g', '84001')).toBe('skipped');
  });

  it('has no action when nothing is new', () => {
    const state = makeState({ achievementLedgers: [ledger({ '80091': [1, 5, 0, 'dev'] })] });
    const plan = planAchievementImport('g', CATALOG, QUESTS, state, parsed(['80091']));
    expect(plan.action).toBeNull();
    expect(plan.impliedQuestsAction).toBeNull();
  });

  it('offers the quests imported auto achievements imply, never missables or done quests', () => {
    const plan = planAchievementImport('g', CATALOG, QUESTS, makeState(), parsed(['84001', '84002', '84003']));
    expect(plan.impliedQuests).toEqual([
      { ref: 'archon-ch1-act1', questId: 'archon-ch1-act1', title: 'Act One', achievementIds: ['84001'] },
      {
        ref: 'archon-ch1-act2|2',
        questId: 'archon-ch1-act2',
        partId: '2',
        title: 'Act Two · Finale',
        achievementIds: ['84002'],
      },
    ]);
    expect(plan.impliedQuestsAction).toEqual({
      kind: 'track.markMany',
      gameId: 'g',
      marks: [
        { ref: 'archon-ch1-act1', state: 'done' },
        { ref: 'archon-ch1-act2|2', state: 'done' },
      ],
    });
    const applied = applyAction(makeState(), plan.impliedQuestsAction!, ctx({ via: 'infer' }));
    expect(questMarkIndex(applied.state.questMarks, 'g').get(questMarkId('g', 'archon-ch1-act2', '2'))).toBe('done');

    const done = makeState({
      questMarks: [questMark('archon-ch1-act1'), questMark('archon-ch1-act2', '2')],
    });
    expect(planAchievementImport('g', CATALOG, QUESTS, done, parsed(['84001', '84002'])).impliedQuests).toEqual([]);
    const allParts = makeState({
      questMarks: [questMark('archon-ch1-act1', '1'), questMark('archon-ch1-act1', '2')],
    });
    expect(planAchievementImport('g', CATALOG, QUESTS, allParts, parsed(['84001'])).impliedQuests).toEqual([]);
  });

  it('ignores links to quests the catalog lacks', () => {
    const plan = planAchievementImport('g', CATALOG, [], makeState(), parsed(['84001']));
    expect(plan.impliedQuests).toEqual([]);
  });
});
