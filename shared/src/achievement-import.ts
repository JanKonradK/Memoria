import { objectRecord } from './internal';
import { achievementState } from './achievements';
import {
  ACHIEVEMENT_GAMES,
  isAchievementGame,
  isTrustedLink,
  type AchievementCatalog,
  type AchievementGameKey,
} from './achievement-catalog';
import { questMarkId, questMarkIndex, type CatalogQuest } from './quests';
import type { AppAction } from './actions';
import type { AppState } from './types';

/**
 * Achievement progress import: UIAF (v1.0/v1.1), Paimon.moe, StarDB.gg,
 * Pom.moe (HSR), WuWa Tracker-style exports, and a generic JSON or CSV list of ids.
 *
 * The same discipline as the pull-history import (connectors/gacha-map.ts):
 * every id is checked against the game's catalog exactly, and an id the
 * catalog does not have is reported back, never guessed at or dropped.
 */

export type AchievementImportFormat =
  'uiaf' | 'paimon-moe' | 'stardb' | 'pom-moe' | 'wuwa-tracker' | 'generic-json' | 'csv';

export interface ParsedAchievementIds {
  /** Finished achievement ids, unique, in id order. */
  ids: string[];
  /** Rows the file carried, finished or not. */
  totalRows: number;
}

export interface ParsedAchievementImport extends ParsedAchievementIds {
  sourceFormat: AchievementImportFormat;
  game: AchievementGameKey;
}

/** Numeric ids in numeric order, then the rest as text. */
export function compareAchievementIds(a: string, b: string): number {
  const numeric = /^\d+$/;
  if (numeric.test(a) && numeric.test(b) && a.length !== b.length) return a.length - b.length;
  return a < b ? -1 : a > b ? 1 : 0;
}

const MAX_ROWS = 20_000;
const ID = /^[^|\s,;]{1,120}$/;

/** An id as text, or null when the value is not one. */
function idOf(value: unknown): string | null {
  if (typeof value === 'number') return Number.isSafeInteger(value) && value >= 0 ? String(value) : null;
  if (typeof value !== 'string') return null;
  const text = value.trim();
  return ID.test(text) ? text : null;
}

function finish(ids: Iterable<string>, totalRows: number): ParsedAchievementIds {
  return { ids: [...new Set(ids)].sort(compareAchievementIds), totalRows };
}

function tooMany(rows: number): void {
  if (rows > MAX_ROWS) throw new Error(`This file has ${rows} rows; an import takes at most ${MAX_ROWS}.`);
}

/**
 * UIAF: `{ info: { uiaf_version }, list: [{ id, timestamp?, current?, status? }] }`.
 * v1.1 statuses 2 (finished) and 3 (reward claimed) count; 0 and 1 are
 * unfinished. v1.0 has no status: listed means finished.
 */
export function parseUiaf(raw: unknown): ParsedAchievementIds {
  const root = objectRecord(raw);
  const info = objectRecord(root?.info);
  if (!root || !info || !Array.isArray(root.list)) throw new Error('This is not a UIAF achievement file.');
  tooMany(root.list.length);
  const ids: string[] = [];
  root.list.forEach((item, index) => {
    const row = objectRecord(item);
    const id = idOf(row?.id);
    if (!row || id == null) throw new Error(`UIAF row ${index + 1} has no achievement id.`);
    const status = row.status;
    if (status === undefined || status === 2 || status === 3) ids.push(id);
    else if (status !== 0 && status !== 1) throw new Error(`UIAF row ${index + 1} has an unknown status.`);
  });
  return finish(ids, root.list.length);
}

/**
 * Paimon.moe's export: `{ achievement: { <category>: { <id>: true } } }`
 * (some copies say `achievements`). True is finished.
 */
export function parsePaimonMoe(raw: unknown): ParsedAchievementIds {
  const root = objectRecord(raw);
  const groups = objectRecord(root?.achievement) ?? objectRecord(root?.achievements);
  if (!groups) throw new Error('This is not a Paimon.moe export.');
  const ids: string[] = [];
  let rows = 0;
  for (const [category, value] of Object.entries(groups)) {
    const marks = objectRecord(value);
    if (!marks) throw new Error(`Paimon.moe category ${category} is not a list of achievements.`);
    for (const [key, done] of Object.entries(marks)) {
      rows++;
      const id = idOf(key);
      if (id == null) throw new Error(`Paimon.moe category ${category} has an entry without an id.`);
      if (typeof done !== 'boolean') throw new Error(`Paimon.moe achievement ${id} is neither done nor open.`);
      if (done) ids.push(id);
    }
  }
  tooMany(rows);
  return finish(ids, rows);
}

const DONE_WORDS = new Set(['done', 'finished', 'completed', 'complete', 'true', 'yes', 'y', 'x', '✓', '2', '3']);
const OPEN_WORDS = new Set(['', 'todo', 'open', 'unfinished', 'false', 'no', 'n', '0', '1', 'invalid']);
const TRUE_WORDS = new Set(['1', 'true', 'yes', 'y', 'x', '✓', 'done']);
const FALSE_WORDS = new Set(['0', 'false', 'no', 'n', '']);

function splitCsvLine(line: string, separator: string): string[] {
  const cells: string[] = [];
  let cell = '';
  let quoted = false;
  for (let i = 0; i < line.length; i++) {
    const char = line[i]!;
    if (quoted) {
      if (char === '"' && line[i + 1] === '"') {
        cell += '"';
        i++;
      } else if (char === '"') quoted = false;
      else cell += char;
    } else if (char === '"') quoted = true;
    else if (char === separator) {
      cells.push(cell);
      cell = '';
    } else cell += char;
  }
  cells.push(cell);
  return cells.map((value) => value.trim());
}

function parseCsv(text: string): ParsedAchievementIds {
  const lines = text.split(/\r\n?|\n/).filter((line) => line.trim() !== '');
  if (!lines.length) throw new Error('This file is empty.');
  const first = lines[0]!;
  const separator = first.includes('\t') ? '\t' : first.includes(';') && !first.includes(',') ? ';' : ',';
  const header = splitCsvLine(first, separator).map((cell) => cell.toLowerCase().replace(/[\s-]+/g, '_'));
  const idColumn = header.findIndex((cell) => cell === 'id' || cell === 'achievement_id' || cell === 'achievementid');
  const rows = idColumn >= 0 ? lines.slice(1) : lines;
  tooMany(rows.length);
  const statusColumn = idColumn >= 0 ? header.indexOf('status') : -1;
  const doneColumn = idColumn >= 0 && statusColumn < 0 ? header.indexOf('done') : -1;
  const ids: string[] = [];
  rows.forEach((line, index) => {
    const lineNo = index + (idColumn >= 0 ? 2 : 1);
    const cells = splitCsvLine(line, separator);
    if (idColumn < 0 && cells.length > 1)
      throw new Error('A CSV with more than one column needs a header row naming its "id" column.');
    const id = idOf(cells[Math.max(idColumn, 0)] ?? '');
    if (id == null) throw new Error(`Line ${lineNo} has no achievement id.`);
    if (statusColumn >= 0) {
      const status = (cells[statusColumn] ?? '').toLowerCase();
      if (DONE_WORDS.has(status)) ids.push(id);
      else if (!OPEN_WORDS.has(status)) throw new Error(`Line ${lineNo} has a status this import does not know.`);
    } else if (doneColumn >= 0) {
      const done = (cells[doneColumn] ?? '').toLowerCase();
      if (TRUE_WORDS.has(done)) ids.push(id);
      else if (!FALSE_WORDS.has(done)) throw new Error(`Line ${lineNo} is neither done nor open.`);
    } else ids.push(id);
  });
  return finish(ids, rows.length);
}

function parseIdList(list: unknown[], label: string): ParsedAchievementIds {
  tooMany(list.length);
  const ids = list.map((value, index) => {
    const id = idOf(value);
    if (id == null) throw new Error(`${label} entry ${index + 1} is not an achievement id.`);
    return id;
  });
  return finish(ids, list.length);
}

function gameOf(value: unknown, game: AchievementGameKey): AchievementGameKey {
  if (value == null) return game;
  if (!isAchievementGame(value))
    throw new Error(`This file names the game "${String(value)}"; imports take ${ACHIEVEMENT_GAMES.join(', ')}.`);
  if (value !== game) throw new Error(`This file is for ${value}, not ${game}.`);
  return value;
}

/**
 * A plain list of finished ids: `{ game?, ids: [...] }`, `[...]`,
 * `{ achievements: [...] }`; or CSV text (an `id` / `achievement_id` column
 * with an optional `status` or `done` column, or one id per line).
 */
export function parseGenericAchievementImport(input: unknown, game: AchievementGameKey): ParsedAchievementImport {
  if (typeof input === 'string') return { sourceFormat: 'csv', game, ...parseCsv(input) };
  if (Array.isArray(input)) return { sourceFormat: 'generic-json', game, ...parseIdList(input, 'List') };
  const root = objectRecord(input);
  if (root) {
    const fileGame = gameOf(root.game, game);
    if (Array.isArray(root.ids))
      return { sourceFormat: 'generic-json', game: fileGame, ...parseIdList(root.ids, 'ids') };
    if (Array.isArray(root.achievements))
      return { sourceFormat: 'generic-json', game: fileGame, ...parseIdList(root.achievements, 'achievements') };
  }
  throw new Error('This file has no list of achievement ids.');
}

/** A flat `{ <id>: true | false }` map: true is finished. */
function parseDoneMap(map: Record<string, unknown>, label: string): ParsedAchievementIds {
  const entries = Object.entries(map);
  tooMany(entries.length);
  const ids: string[] = [];
  for (const [key, done] of entries) {
    const id = idOf(key);
    if (id == null) throw new Error(`${label} has an entry without an id.`);
    if (typeof done !== 'boolean') throw new Error(`${label} achievement ${id} is neither done nor open.`);
    if (done) ids.push(id);
  }
  return finish(ids, entries.length);
}

/** A flat map, not Paimon.moe's per-category one: every value is true or false. */
function isDoneMap(value: unknown): value is Record<string, unknown> {
  const map = objectRecord(value);
  if (!map) return false;
  const values = Object.values(map);
  return values.length > 0 && values.every((done) => typeof done === 'boolean');
}

/** Where each game's progress sits in a StarDB export with a section per game. */
const STARDB_SECTIONS: Record<AchievementGameKey, readonly string[]> = {
  genshin: ['gi', 'genshin'],
  hsr: ['hsr'],
  zzz: ['zzz'],
  wuwa: ['wuwa'],
};
const STARDB_SECTION_KEYS = new Set(Object.values(STARDB_SECTIONS).flat());

/** The `{ hsr: { achievements } , … }` map of a StarDB export, at the top or under `user`. */
function starDbSections(root: Record<string, unknown>): Record<string, unknown> | null {
  for (const holder of [root, objectRecord(root.user)]) {
    if (!holder) continue;
    const hit = Object.entries(holder).some(
      ([key, value]) => STARDB_SECTION_KEYS.has(key) && Array.isArray(objectRecord(value)?.achievements),
    );
    if (hit) return holder;
  }
  return null;
}

/** StarDB lists ids, or `{ id, completed? }` rows where a missing `completed` means finished. */
function parseStarDbList(list: unknown[]): ParsedAchievementIds {
  tooMany(list.length);
  const ids: string[] = [];
  list.forEach((value, index) => {
    const row = objectRecord(value);
    const id = idOf(row ? row.id : value);
    if (id == null) throw new Error(`StarDB entry ${index + 1} is not an achievement id.`);
    const completed = row?.completed;
    if (completed !== undefined && typeof completed !== 'boolean')
      throw new Error(`StarDB achievement ${id} is neither done nor open.`);
    if (completed !== false) ids.push(id);
  });
  return finish(ids, list.length);
}

/**
 * StarDB.gg's export: a section per game (`{ hsr: { achievements: [...] },
 * zzz: …, gi: …, wuwa: … }`, at the top or under `user`), or one game's
 * `{ user?, achievements: [...] }`. Entries are ids or `{ id, completed? }`.
 */
export function parseStarDb(raw: unknown, game: AchievementGameKey): ParsedAchievementIds {
  const root = objectRecord(raw);
  if (!root) throw new Error('This is not a StarDB export.');
  const sections = starDbSections(root);
  if (sections) {
    const key = STARDB_SECTIONS[game].find((name) => objectRecord(sections[name]));
    const list = key != null ? objectRecord(sections[key])?.achievements : undefined;
    if (!Array.isArray(list)) throw new Error(`This StarDB export has no ${game} achievements.`);
    return parseStarDbList(list);
  }
  if (Array.isArray(root.achievements)) return parseStarDbList(root.achievements);
  throw new Error('This is not a StarDB export.');
}

/**
 * Pom.moe's HSR export: a flat `{ <id>: true | false }` map under
 * `achievements`, `achievement` or `data.achievements` (Paimon.moe nests one
 * map per category instead).
 */
export function parsePomMoe(raw: unknown): ParsedAchievementIds {
  const root = objectRecord(raw);
  const map = [root?.achievements, root?.achievement, objectRecord(root?.data)?.achievements].find(isDoneMap);
  if (!map) throw new Error('This is not a Pom.moe export.');
  return parseDoneMap(map, 'Pom.moe');
}

/**
 * WuWa Tracker, Seelie and Astrite.gg exports: `achievements`,
 * `completedAchievements` or `data.achievements`, each either a
 * `{ <id>: true | false }` map or a list of finished ids.
 */
export function parseWuwaTracker(raw: unknown): ParsedAchievementIds {
  const root = objectRecord(raw);
  for (const value of [root?.completedAchievements, root?.achievements, objectRecord(root?.data)?.achievements]) {
    if (Array.isArray(value)) return parseIdList(value, 'WuWa Tracker');
    if (isDoneMap(value)) return parseDoneMap(value, 'WuWa Tracker');
  }
  throw new Error('This is not a WuWa Tracker export.');
}

/** A StarDB export: sections per game, a `user` beside the list, or `{ id, completed }` rows. */
function isStarDb(root: Record<string, unknown>): boolean {
  if (starDbSections(root)) return true;
  if (!Array.isArray(root.achievements)) return false;
  return objectRecord(root.user) != null || root.achievements.some((item) => objectRecord(item) != null);
}

/**
 * Reads an export of any supported kind, tried in order: UIAF, Paimon.moe
 * (per-category maps), StarDB, a flat done map (Pom.moe for HSR, WuWa Tracker
 * for WuWa), generic JSON, then CSV. Throws a message fit to show the player.
 */
export function detectAndParseAchievementImport(text: string, game: AchievementGameKey): ParsedAchievementImport {
  if (!isAchievementGame(game)) throw new Error('Achievement imports cover Genshin, HSR, ZZZ and WuWa.');
  const body = text.replace(/^\uFEFF/, '').trim();
  if (!body) throw new Error('This file is empty.');
  if (body.startsWith('{') || body.startsWith('[')) {
    let raw: unknown;
    try {
      raw = JSON.parse(body);
    } catch {
      throw new Error('This file is not valid JSON.');
    }
    const root = objectRecord(raw);
    if (root && objectRecord(root.info) && Array.isArray(root.list))
      return { sourceFormat: 'uiaf', game, ...parseUiaf(raw) };
    if (!root) return parseGenericAchievementImport(raw, game);
    const fileGame = gameOf(root.game, game);
    const nested = [root.achievement, root.achievements].find((value) => objectRecord(value) && !isDoneMap(value));
    if (nested) return { sourceFormat: 'paimon-moe', game: fileGame, ...parsePaimonMoe(raw) };
    if (isStarDb(root)) return { sourceFormat: 'stardb', game: fileGame, ...parseStarDb(raw, fileGame) };
    const data = objectRecord(root.data);
    const flat = isDoneMap(root.achievements) || isDoneMap(root.achievement) || isDoneMap(data?.achievements);
    const tracker = root.completedAchievements !== undefined || Array.isArray(data?.achievements);
    if (fileGame === 'wuwa' && (flat || tracker))
      return { sourceFormat: 'wuwa-tracker', game: fileGame, ...parseWuwaTracker(raw) };
    if (flat)
      return { sourceFormat: fileGame === 'hsr' ? 'pom-moe' : 'generic-json', game: fileGame, ...parsePomMoe(raw) };
    // The same shapes from another game's tracker: read exactly, named for what they are.
    if (tracker) return { sourceFormat: 'generic-json', game: fileGame, ...parseWuwaTracker(raw) };
    return parseGenericAchievementImport(raw, game);
  }
  return parseGenericAchievementImport(body, game);
}

export interface ImpliedQuest {
  /** The node ref the offer marks: the quest, or `quest|part`. */
  ref: string;
  questId: string;
  partId?: string;
  title: string;
  /** The imported achievements that imply it. */
  achievementIds: string[];
}

export interface AchievementImportPlan {
  sourceFormat: AchievementImportFormat;
  game: AchievementGameKey;
  totalRows: number;
  /** Imported ids the catalog has. */
  matchedIds: string[];
  /** Of those, already done here. */
  alreadyDone: string[];
  /** Of those, newly done by applying `action`. */
  newlyDone: string[];
  /** Imported ids the catalog does not have: reported, never applied. */
  unknownIds: string[];
  /** One `track.markMany` for `newlyDone`; dispatch with `{ via: 'import', provider: sourceFormat }`. */
  action: AppAction | null;
  /** Quests an imported `auto` achievement says are finished but are not marked so. */
  impliedQuests: ImpliedQuest[];
  /** An offer, never applied on its own; dispatch with `{ via: 'infer' }`. */
  impliedQuestsAction: AppAction | null;
}

/**
 * What an import would change for one account (`gameId`): ids matched
 * exactly against the catalog, the one action that marks the new ones done,
 * and the quests the imported achievements imply.
 */
export function planAchievementImport(
  gameId: string,
  catalog: Pick<AchievementCatalog, 'achievements'>,
  quests: readonly CatalogQuest[],
  state: Pick<AppState, 'achievementLedgers' | 'questMarks'>,
  parsed: ParsedAchievementImport,
): AchievementImportPlan {
  const byId = new Map(catalog.achievements.map((ach) => [ach.id, ach]));
  const matchedIds: string[] = [];
  const unknownIds: string[] = [];
  for (const id of parsed.ids) (byId.has(id) ? matchedIds : unknownIds).push(id);
  matchedIds.sort(compareAchievementIds);
  unknownIds.sort(compareAchievementIds);
  const alreadyDone = matchedIds.filter((id) => achievementState(state, gameId, id) === 'done');
  const doneSet = new Set(alreadyDone);
  const newlyDone = matchedIds.filter((id) => !doneSet.has(id));

  const marks = questMarkIndex(state.questMarks ?? [], gameId);
  const lines = new Map(quests.map((quest) => [quest.id, quest]));
  const implied = new Map<string, ImpliedQuest>();
  for (const id of matchedIds) {
    const ach = byId.get(id)!;
    if (ach.grant !== 'auto' || !isTrustedLink(ach) || ach.quest == null) continue;
    const quest = lines.get(ach.quest);
    if (!quest) continue;
    if (marks.get(questMarkId(gameId, quest.id)) === 'done') continue;
    const part = ach.part != null ? quest.parts.find((item) => item.id === ach.part) : undefined;
    if (ach.part != null) {
      if (!part || marks.get(questMarkId(gameId, quest.id, part.id)) === 'done') continue;
    } else {
      if (quest.parts.every((item) => marks.get(questMarkId(gameId, quest.id, item.id)) === 'done')) continue;
    }
    const ref = part ? `${quest.id}|${part.id}` : quest.id;
    const entry = implied.get(ref) ?? {
      ref,
      questId: quest.id,
      ...(part ? { partId: part.id } : {}),
      title: part ? `${quest.title} · ${part.title}` : quest.title,
      achievementIds: [],
    };
    entry.achievementIds.push(id);
    implied.set(ref, entry);
  }
  const impliedQuests = [...implied.values()].sort((a, b) => (a.ref < b.ref ? -1 : a.ref > b.ref ? 1 : 0));

  return {
    sourceFormat: parsed.sourceFormat,
    game: parsed.game,
    totalRows: parsed.totalRows,
    matchedIds,
    alreadyDone,
    newlyDone,
    unknownIds,
    action: newlyDone.length
      ? {
          kind: 'track.markMany',
          gameId,
          marks: newlyDone.map((id) => ({ ref: `ach:${id}`, state: 'done' as const })),
        }
      : null,
    impliedQuests,
    impliedQuestsAction: impliedQuests.length
      ? {
          kind: 'track.markMany',
          gameId,
          marks: impliedQuests.map((quest) => ({ ref: quest.ref, state: 'done' as const })),
        }
      : null,
  };
}
