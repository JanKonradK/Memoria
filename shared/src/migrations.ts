import { RECORD_COLLECTIONS, compareHlc, legacyHlc } from './hlc';
import { eventRef, markTarget } from './actions';
import { questMarkId } from './quests';
import { HlcSchema } from './validation';
import type { AppState, Snapshot } from './types';
import { CURRENT_SCHEMA_VERSION } from './types';
import { objectRecord } from './internal';
import { presetForGame } from './presets';
import { effectiveResourceKind } from './tracking';

export type StateMigration = (raw: unknown) => unknown;

/** The preset a raw game row came from, tolerating any shape a legacy document holds. */
function presetKeyOf(game: Record<string, unknown>): string | undefined {
  return presetForGame({
    name: typeof game.name === 'string' ? game.name : '',
    short: typeof game.short === 'string' ? game.short : '',
    presetKey: typeof game.presetKey === 'string' ? game.presetKey : undefined,
  })?.key;
}

function migrateGenshinPalette(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games)) return raw;
  let changed = false;
  const games = state.games.map((item) => {
    const game = objectRecord(item);
    if (!game || presetKeyOf(game) !== 'genshin') return item;

    // Both earlier Genshin palettes: the Mora gold this migration replaces, and
    // the near-white it replaced before that — a legacy document can still be
    // sitting on either, and all three accounts have to end up on one pair.
    const oldPalette = typeof game.color === 'string' && ['#8d6f26', '#fefef3'].includes(game.color.toLowerCase());
    const missingTitleFont = typeof game.titleFont !== 'string' || game.titleFont.trim() === '';
    if (!oldPalette && !missingTitleFont) return item;
    changed = true;
    return {
      ...game,
      ...(oldPalette ? { color: '#f8efdb', color2: '#d8c9b4' } : {}),
      ...(missingTitleFont ? { titleFont: "'Cinzel', serif" } : {}),
    };
  });
  return changed ? { ...state, games } : raw;
}

/** A migration that removes retired fields from every row of one collection. */
function stripKeys(collection: string, ...keys: string[]): StateMigration {
  return (raw) => {
    const state = objectRecord(raw);
    const rows = state?.[collection];
    if (!state || !Array.isArray(rows)) return raw;
    let changed = false;
    const cleaned = rows.map((item) => {
      const row = objectRecord(item);
      if (!row || !keys.some((key) => key in row)) return item;
      const clean = { ...row };
      for (const key of keys) delete clean[key];
      changed = true;
      return clean;
    });
    return changed ? { ...state, [collection]: cleaned } : raw;
  };
}

const stripResourceIcons = stripKeys('resources', 'icon');
const stripGameCardDisplayToggles = stripKeys('games', 'hideProgressRing', 'hideEventStrip');

function migrateCrystalflyTrapTimer(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games) || !Array.isArray(state.tasks)) return raw;
  const genshinGameIds = new Set(
    state.games.flatMap((item) => {
      const game = objectRecord(item);
      if (!game || typeof game.id !== 'string') return [];
      return presetKeyOf(game) === 'genshin' ? [game.id] : [];
    }),
  );
  let changed = false;
  const tasks = state.tasks.map((item) => {
    const task = objectRecord(item);
    if (
      !task ||
      task.name !== 'Crystalfly Trap (Crystal Cores)' ||
      typeof task.gameId !== 'string' ||
      !genshinGameIds.has(task.gameId) ||
      task.mode !== undefined
    ) {
      return item;
    }
    changed = true;
    return {
      ...task,
      mode: 'timer',
      timerDurationMinutes: 10_080,
      timerStepMinutes: 720,
      timerEndsAt: null,
    };
  });
  return changed ? { ...state, tasks } : raw;
}

/** Apply the revised routines once, including existing accounts. */
function migrateRoutineDefaults(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games) || !Array.isArray(state.tasks)) return raw;
  // Migrations must produce the same records on devices with different clocks.
  const changedAt = ['games', 'tasks', 'completions']
    .flatMap((key) => (Array.isArray(state[key]) ? (state[key] as unknown[]) : []))
    .map(objectRecord)
    .reduce(
      (at, row) =>
        Math.max(at, typeof row?.updatedAt === 'number' && Number.isFinite(row.updatedAt) ? row.updatedAt + 1 : 0),
      0,
    );
  const games = state.games
    .map(objectRecord)
    .filter((game): game is Record<string, unknown> => Boolean(game && !game.deleted));
  const gamePresets = new Map(games.map((game) => [game.id, presetKeyOf(game)]));
  const completions = Array.isArray(state.completions) ? state.completions.map(objectRecord) : [];
  const tasks = state.tasks.map((rawTask) => {
    const task = objectRecord(rawTask);
    if (!task || task.deleted) return rawTask;
    const game = gamePresets.get(task.gameId);
    const matches = (key: string, name: string) =>
      task.presetTaskKey === key || (!task.presetTaskKey && task.name === name);
    const updatedAt = Math.max(changedAt, Number(task.updatedAt ?? 0) + 1);
    if (game === 'nte' && matches('nte-mews-flash', 'Mews Flash lottery') && task.name === 'Mews Flash lottery') {
      return { ...task, deleted: true, updatedAt };
    }
    if (game !== 'genshin') return rawTask;
    if (
      (matches('genshin-commissions', 'Daily Commissions ×4') && task.countTarget === 4) ||
      (matches('genshin-random-events', 'Random Events ×10') && task.countTarget === 10)
    ) {
      if (task.mode !== 'count') return rawTask;
      const next: Record<string, unknown> = { ...task, mode: 'check', updatedAt };
      delete next.countTarget;
      return next;
    }
    const minutes = matches('genshin-parametric', 'Parametric Transformer')
      ? 9_960
      : matches('genshin-crystalfly', 'Crystalfly Trap (Crystal Cores)')
        ? 10_080
        : null;
    if (minutes == null || (task.mode !== undefined && task.mode !== 'check') || task.timerDurationMinutes != null)
      return rawTask;
    const lastUse = completions
      .filter((row) => row != null && row.taskId === task.id && row.done)
      .reduce((latest, row) => Math.max(latest, Number(row?.updatedAt ?? 0)), 0);
    return {
      ...task,
      mode: 'timer',
      timerDurationMinutes: minutes,
      timerStepMinutes: 720,
      timelineLinked: false,
      timerEndsAt: task.timerEndsAt ?? (lastUse ? lastUse + minutes * 60_000 : null),
      updatedAt,
    };
  });
  // A tombstone counts as present: never restore a task the player removed.
  const hasRoutine = (gameId: unknown, key: string, name: string) =>
    tasks.some((rawTask) => {
      const task = objectRecord(rawTask);
      return task != null && task.gameId === gameId && (task.presetTaskKey === key || task.name === name);
    });

  for (const game of games) {
    if (gamePresets.get(game.id) !== 'wuwa') continue;
    if (hasRoutine(game.id, 'wuwa-tacet-fields', 'Tacet Fields ×4')) continue;
    tasks.push({
      id: `preset-task:${String(game.id)}:wuwa-tacet-fields`,
      gameId: game.id,
      presetTaskKey: 'wuwa-tacet-fields',
      name: 'Tacet Fields ×4',
      cadence: 'daily',
      mode: 'count',
      countTarget: 4,
      intervalDays: 1,
      anchorAt: changedAt,
      core: false,
      sort: 1,
      updatedAt: changedAt,
    });
  }
  const chips = Array.isArray(state.chips) ? [...state.chips] : [];
  for (const game of games) {
    if (gamePresets.get(game.id) !== 'uma') continue;
    if (!hasRoutine(game.id, 'uma-independent-training', 'Independent Training')) {
      tasks.push({
        id: `preset-task:${String(game.id)}:uma-independent-training`,
        gameId: game.id,
        presetTaskKey: 'uma-independent-training',
        name: 'Independent Training',
        cadence: 'custom',
        mode: 'timer',
        timerDurationMinutes: 50,
        timerEndsAt: null,
        intervalDays: 1,
        anchorAt: changedAt,
        timelineLinked: false,
        core: false,
        sort: 0,
        updatedAt: changedAt,
      });
    }
    if (
      !chips.some((rawChip) => {
        const chip = objectRecord(rawChip);
        return chip != null && chip.gameId === game.id && chip.label === 'Independent Training';
      })
    ) {
      chips.push({
        id: `preset-chip:${String(game.id)}:uma-independent-training`,
        gameId: game.id,
        label: 'Independent Training',
        delta: -30,
        sort: 0,
        updatedAt: changedAt,
      });
    }
  }
  return { ...state, tasks, chips };
}

/** No local time or random device id: every copy of a v9 document upgrades identically. */
function migrateChangeClocks(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state) return raw;
  const stamp = (rawRow: unknown): unknown => {
    const row = objectRecord(rawRow);
    if (!row) return rawRow;
    const at = typeof row.updatedAt === 'number' ? row.updatedAt : typeof row.takenAt === 'number' ? row.takenAt : 0;
    return {
      ...row,
      hlc: row.hlc ?? legacyHlc(Number.isFinite(at) ? at : 0),
      deviceId: row.deviceId ?? 'Unknown device',
    };
  };
  const result = { ...state };
  for (const key of RECORD_COLLECTIONS) if (Array.isArray(state[key])) result[key] = state[key].map(stamp);
  const settings = objectRecord(stamp(state.settings));
  if (settings) {
    const fields = objectRecord(settings.fieldUpdatedAt) ?? {};
    result.settings = {
      ...settings,
      fieldHlc:
        settings.fieldHlc ??
        Object.fromEntries(
          ['quietStart', 'quietEnd', 'localTz', 'sleepHours'].map((field) => [
            field,
            legacyHlc(
              typeof fields[field] === 'number'
                ? (fields[field] as number)
                : typeof settings.updatedAt === 'number'
                  ? settings.updatedAt
                  : 0,
            ),
          ]),
        ),
    };
  }
  return result;
}

/**
 * NTE 1.5 (2026-11-11) added overflow storage: Character Pixels overflow into
 * Photo Paper Supply (2,400) and City Stamina into City Stamina Reserve
 * (1,000), so Monday's refill no longer wipes the leftover and the "Empty City
 * Stamina before Monday" routine has nothing left to protect.
 *
 * A changed row keeps its wall time and device and advances its counter by one,
 * so every device upgrades to the same clock and the upgrade wins over the row
 * it replaces. A reserve the player already set is left alone.
 */
function migrateNteReserves(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games)) return raw;
  const nteGames = new Set(
    state.games
      .map(objectRecord)
      .filter((game): game is Record<string, unknown> => Boolean(game && !game.deleted && presetKeyOf(game) === 'nte'))
      .map((game) => game.id),
  );
  if (nteGames.size === 0) return raw;
  const RESERVES: Record<string, { reserveCap: number; reserveLabel: string }> = {
    'Character Pixels': { reserveCap: 2400, reserveLabel: 'Photo Paper Supply' },
    'City Stamina': { reserveCap: 1000, reserveLabel: 'City Stamina Reserve' },
  };
  const resources = Array.isArray(state.resources)
    ? state.resources.map((rawRow) => {
        const row = objectRecord(rawRow);
        if (!row || row.deleted || !nteGames.has(row.gameId) || typeof row.name !== 'string') return rawRow;
        const reserve = RESERVES[row.name];
        if (!reserve || (typeof row.reserveCap === 'number' && row.reserveCap > 0)) return rawRow;
        return { ...row, ...reserve, ...bumpRow(row) };
      })
    : state.resources;
  const tasks = Array.isArray(state.tasks)
    ? state.tasks.map((rawRow) => {
        const row = objectRecord(rawRow);
        if (!row || row.deleted || !nteGames.has(row.gameId)) return rawRow;
        // Only the routine as shipped; a renamed one is the player's own.
        if (row.name !== 'Empty City Stamina before Monday') return rawRow;
        if (row.presetTaskKey !== undefined && row.presetTaskKey !== 'nte-city-stamina') return rawRow;
        return { ...row, deleted: true, ...bumpRow(row) };
      })
    : state.tasks;
  return { ...state, resources, tasks };
}

/**
 * The clock bump a migration or content normalizer gives a changed row, so
 * every device lands on the same one.
 */
function bumpRow(row: Record<string, unknown>) {
  const clock = objectRecord(row.hlc);
  const updatedAt = typeof row.updatedAt === 'number' && Number.isFinite(row.updatedAt) ? row.updatedAt : 0;
  return {
    updatedAt: updatedAt + 1,
    ...(clock && typeof clock.wall === 'number' && typeof clock.counter === 'number'
      ? { hlc: { ...clock, counter: clock.counter + 1 } }
      : {}),
  };
}

/**
 * Two NTE corrections. Its Europe server keeps a fixed UTC+1 clock all year,
 * not Central European summer time; and City Stamina has no reserve, so the one
 * the 1.5 migration added is taken off again. A reserve the player set up
 * themselves (any other size or label) is left alone.
 */
function migrateNteCorrections(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games)) return raw;
  const nteGames = new Set<unknown>();
  const games = state.games.map((rawRow) => {
    const row = objectRecord(rawRow);
    if (!row || row.deleted || presetKeyOf(row) !== 'nte') return rawRow;
    nteGames.add(row.id);
    return row.tz === 'Europe/Warsaw' ? { ...row, tz: 'Etc/GMT-1', ...bumpRow(row) } : rawRow;
  });
  if (nteGames.size === 0) return raw;
  const resources = Array.isArray(state.resources)
    ? state.resources.map((rawRow) => {
        const row = objectRecord(rawRow);
        if (!row || row.deleted || !nteGames.has(row.gameId) || row.name !== 'City Stamina') return rawRow;
        if (row.reserveCap !== 1000 || row.reserveLabel !== 'City Stamina Reserve') return rawRow;
        const next: Record<string, unknown> = { ...row, reserveCap: 0, ...bumpRow(row) };
        delete next.reserveLabel;
        delete next.reserveRegenMinutes;
        return next;
      })
    : state.resources;
  return { ...state, games, resources };
}

/**
 * Schema 14: event progress moves from the event row (`done`, `partsDone`) to
 * an `ev:<sourceKey>` (or `ev:id:<id>`) quest mark, the one place every tree,
 * Today and calendar reader looks. The mark copies the event row's clock and
 * `updatedAt`, so every device emits byte-identical marks and they merge as
 * one. An existing mark at least as new as the event row is the player's
 * later word and is kept. The event rows are left as they are.
 */
function migrateEventMarks(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state) return raw;
  const marks = Array.isArray(state.questMarks) ? [...state.questMarks] : [];
  const markIndex = new Map<string, number>();
  marks.forEach((item, index) => {
    const mark = objectRecord(item);
    if (mark && typeof mark.id === 'string') markIndex.set(mark.id, index);
  });
  const clockOf = (row: Record<string, unknown>) => {
    const parsed = HlcSchema.safeParse(row.hlc);
    if (parsed.success) return parsed.data;
    return legacyHlc(typeof row.updatedAt === 'number' ? row.updatedAt : 0);
  };
  for (const item of Array.isArray(state.events) ? state.events : []) {
    const event = objectRecord(item);
    if (!event || event.deleted || typeof event.id !== 'string' || typeof event.gameId !== 'string') continue;
    const partsDone = typeof event.partsDone === 'number' ? event.partsDone : 0;
    if (event.done !== true && !(partsDone > 0)) continue;
    const sourceKey = typeof event.sourceKey === 'string' && event.sourceKey ? event.sourceKey : undefined;
    const ref = eventRef({ id: event.id, sourceKey });
    const target = markTarget(ref);
    if (!target) continue;
    const clock = clockOf(event);
    const ids = [questMarkId(event.gameId, `ev:id:${event.id}`)];
    if (sourceKey) ids.push(questMarkId(event.gameId, `ev:${sourceKey}`));
    const newer = ids.some((id) => {
      const index = markIndex.get(id);
      const mark = index == null ? null : objectRecord(marks[index]);
      return mark != null && compareHlc(clockOf(mark), clock) >= 0;
    });
    if (newer) continue;
    const id = questMarkId(event.gameId, target.questId);
    const mark = {
      id,
      gameId: event.gameId,
      questId: target.questId,
      state: event.done === true ? 'done' : 'partial',
      updatedAt: typeof event.updatedAt === 'number' ? event.updatedAt : clock.wall,
      hlc: clock,
      deviceId: clock.device,
    };
    const index = markIndex.get(id);
    if (index == null) {
      markIndex.set(id, marks.length);
      marks.push(mark);
    } else marks[index] = mark;
  }
  return {
    ...state,
    questMarks: marks,
    achievementLedgers: Array.isArray(state.achievementLedgers) ? state.achievementLedgers : [],
  };
}

/** Keys are source versions; each migration advances its input by one version. */
export const MIGRATIONS: Readonly<Record<number, StateMigration>> = {
  3: migrateGenshinPalette,
  4: stripResourceIcons,
  5: stripGameCardDisplayToggles,
  6: migrateCrystalflyTrapTimer,
  7: migrateRoutineDefaults,
  9: migrateChangeClocks,
  10: migrateNteReserves,
  12: migrateNteCorrections,
  13: migrateEventMarks,
  // 8 -> 9 changes nothing: it only marks documents that may carry savings plans.
};

/**
 * Content normalizers: corrections to preset-derived content (a wrong reset
 * zone, a retired routine, a stale reserve) that do NOT change the document's
 * shape.
 *
 * Future preset fixes belong here, not in MIGRATIONS. A schema bump is a sync
 * protocol change: every device on the old version is refused (426) until it
 * updates, so bumping CURRENT_SCHEMA_VERSION for a content fix locks out
 * phones for no structural reason. These run on EVERY normalization, at the
 * current version, so each one must be:
 *
 * - idempotent: f(f(x)) deep-equals f(x), and it returns its input unchanged
 *   (the same reference) when nothing applies;
 * - deterministic: no Date.now(), no random ids, no device-local zone. Every
 *   device must turn the same document into the same records, whatever its
 *   clock, or the copies stop converging. Stamp a changed row with bumpRow(),
 *   which derives its clock from the row itself;
 * - conservative: it only touches rows still exactly as the preset shipped
 *   them. Anything the player edited is theirs and is left alone, and a
 *   tombstone is never revived.
 */
const SHORT_PRESET_RESOURCES: readonly { preset: string; oldName: string; nextName: string }[] = [
  { preset: 'nikke', oldName: 'Outpost Defense (hours stored)', nextName: 'Outpost Defense' },
  { preset: 'crumble', oldName: 'Auto Hunt (hours banked)', nextName: 'Auto Hunt' },
];

const SHORT_PRESET_TASKS: readonly { preset: string; key: string; oldName: string; nextName: string }[] = [
  { preset: 'genshin', key: 'genshin-expeditions', oldName: 'Expeditions (collect + resend)', nextName: 'Expeditions' },
  {
    preset: 'genshin',
    key: 'genshin-crystalfly',
    oldName: 'Crystalfly Trap (Crystal Cores)',
    nextName: 'Crystalfly Trap',
  },
  { preset: 'hsr', key: 'hsr-assignments', oldName: 'Assignments (collect)', nextName: 'Assignments' },
  {
    preset: 'hsr',
    key: 'hsr-universe',
    oldName: 'Weekly points: Divergent Universe / Currency Wars',
    nextName: 'Currency Wars / DU points',
  },
  {
    preset: 'hsr',
    key: 'hsr-embers-exchange',
    oldName: 'Embers Exchange: Passes for Undying Embers',
    nextName: 'Embers Exchange',
  },
  { preset: 'zzz', key: 'zzz-coffee', oldName: 'Coffee (+80 Battery)', nextName: 'Coffee' },
  { preset: 'zzz', key: 'zzz-ridu', oldName: 'Ridu Weekly (800 points)', nextName: 'Ridu Weekly (800)' },
  {
    preset: 'zzz',
    key: 'zzz-hollow-zero',
    oldName: 'Hollow Zero bounties (8,000 Shadow Crystal Data)',
    nextName: 'Hollow Zero bounties',
  },
  {
    preset: 'zzz',
    key: 'zzz-residual-signal',
    oldName: 'Signal Shop: 5 Encrypted Master Tapes for Fading Signal',
    nextName: 'Signal Shop: Master Tapes',
  },
  {
    preset: 'wuwa',
    key: 'wuwa-roguelike',
    oldName: 'Thousand Gateways / Phantasma Dreamland (160 Astrite)',
    nextName: 'Thousand Gateways / Dreamland',
  },
  {
    preset: 'wuwa',
    key: 'wuwa-souvenir-store',
    oldName: 'Item Exchange: Tides for Oscillated Coral (×7 each)',
    nextName: 'Coral Exchange ×7',
  },
  {
    preset: 'nte',
    key: 'nte-daily-quests',
    oldName: 'Daily quests / 100 Participation',
    nextName: 'Daily quests (100)',
  },
  {
    preset: 'nte',
    key: 'nte-special-commissions',
    oldName: 'Special Delivery Commission (Old Mailbox)',
    nextName: 'Special Delivery',
  },
  {
    preset: 'nte',
    key: 'nte-city-stamina-spend',
    oldName: 'City Stamina before the Monday refill',
    nextName: 'City Stamina weekly',
  },
  {
    preset: 'nte',
    key: 'nte-tycoon-fund',
    oldName: 'Tycoon Incentive Fund (1M Fons)',
    nextName: 'Tycoon Incentive Fund',
  },
  { preset: 'lads', key: 'lads-supply-claims', oldName: 'Supply claims (noon + night)', nextName: 'Supply claims' },
  { preset: 'lads', key: 'lads-friend-stamina', oldName: 'Friend Stamina (send + claim)', nextName: 'Friend Stamina' },
  {
    preset: 'lads',
    key: 'lads-galaxy-explorer',
    oldName: 'Galaxy Explorer (collect + resend)',
    nextName: 'Galaxy Explorer',
  },
  { preset: 'lads', key: 'lads-weekly-agenda', oldName: 'Weekly Agenda (all tiers)', nextName: 'Weekly Agenda' },
  { preset: 'uma', key: 'uma-daily-missions', oldName: 'Daily Missions (30 Carats)', nextName: 'Daily Missions' },
  {
    preset: 'nikke',
    key: 'nikke-daily-missions',
    oldName: 'Daily Missions (100 points)',
    nextName: 'Daily Missions (100)',
  },
  { preset: 'nikke', key: 'nikke-social-points', oldName: 'Social Points (send + claim)', nextName: 'Social Points' },
  {
    preset: 'nikke',
    key: 'nikke-weekly-missions',
    oldName: 'Weekly Missions (100 points)',
    nextName: 'Weekly Missions (100)',
  },
  {
    preset: 'endfield',
    key: 'endfield-dijiang',
    oldName: 'Dijiang cabins (collect + restock)',
    nextName: 'Dijiang cabins',
  },
  {
    preset: 'endfield',
    key: 'endfield-outpost-trade',
    oldName: 'Outpost trade before Stock Bills cap',
    nextName: 'Stock Bills outpost trade',
  },
  {
    preset: 'endfield',
    key: 'endfield-weekly-routine',
    oldName: 'Weekly Routine (10 points)',
    nextName: 'Weekly Routine (10)',
  },
  {
    preset: 'endfield',
    key: 'endfield-etchspace',
    oldName: 'Etchspace Salvage focus commissions ×3',
    nextName: 'Etchspace Salvage ×3',
  },
  {
    preset: 'endfield',
    key: 'endfield-stock-redistribution',
    oldName: 'Stock Redistribution weekly goods',
    nextName: 'Stock Redistribution',
  },
  {
    preset: 'crumble',
    key: 'crumble-guild-conquest',
    oldName: 'Guild Conquest hits before Monday 12:00',
    nextName: 'Guild Conquest hits',
  },
];

/** Shortens verbose preset-shipped resource and task names without touching user edits or tombstones. */
function shortenPresetCopy(raw: unknown): unknown {
  const state = objectRecord(raw);
  if (!state || !Array.isArray(state.games)) return raw;
  const presetByGame = new Map<unknown, string>();
  for (const rawGame of state.games) {
    const game = objectRecord(rawGame);
    if (!game || game.deleted) continue;
    const key = presetKeyOf(game);
    if (key) presetByGame.set(game.id, key);
  }
  if (presetByGame.size === 0) return raw;

  let changed = false;
  let nextResources = state.resources;
  if (Array.isArray(state.resources)) {
    let resChanged = false;
    const mapped = state.resources.map((rawRow) => {
      const row = objectRecord(rawRow);
      if (!row || row.deleted || typeof row.name !== 'string') return rawRow;
      const preset = presetByGame.get(row.gameId);
      if (!preset) return rawRow;
      const rule = SHORT_PRESET_RESOURCES.find((item) => item.preset === preset && item.oldName === row.name);
      if (!rule) return rawRow;
      resChanged = true;
      return { ...row, name: rule.nextName, ...bumpRow(row) };
    });
    if (resChanged) {
      nextResources = mapped;
      changed = true;
    }
  }

  let nextTasks = state.tasks;
  if (Array.isArray(state.tasks)) {
    let taskChanged = false;
    const mapped = state.tasks.map((rawRow) => {
      const row = objectRecord(rawRow);
      if (!row || row.deleted || typeof row.name !== 'string') return rawRow;
      const preset = presetByGame.get(row.gameId);
      if (!preset) return rawRow;
      const rule = SHORT_PRESET_TASKS.find(
        (item) =>
          item.preset === preset &&
          item.oldName === row.name &&
          (row.presetTaskKey === undefined || row.presetTaskKey === item.key),
      );
      if (!rule) return rawRow;
      taskChanged = true;
      return { ...row, name: rule.nextName, ...bumpRow(row) };
    });
    if (taskChanged) {
      nextTasks = mapped;
      changed = true;
    }
  }

  return changed ? { ...state, resources: nextResources, tasks: nextTasks } : raw;
}

export const CONTENT_NORMALIZERS: readonly StateMigration[] = [shortenPresetCopy];

/** Applies every content normalizer in order. Returns `raw` itself when none applies. */
export function normalizeContent(raw: unknown, normalizers: readonly StateMigration[] = CONTENT_NORMALIZERS): unknown {
  let state = raw;
  for (const normalize of normalizers) {
    if (!objectRecord(state)) return state;
    state = normalize(state);
  }
  return state;
}

/**
 * Schema versions 1 -> 2 and 2 -> 3 were migrated implicitly by
 * inferLegacyResource and inferLegacyTask during normalization. Content
 * normalizers run after the version steps, on current documents too.
 */
export function migrateState(raw: unknown): unknown {
  let state = raw;
  const record = objectRecord(state);
  if (!record) return raw;
  if (typeof record.schemaVersion === 'number' && record.schemaVersion > CURRENT_SCHEMA_VERSION) {
    throw new Error('This data needs a newer version of Memoria. Update the app before opening it.');
  }
  let version =
    typeof record.schemaVersion === 'number' && Number.isInteger(record.schemaVersion) && record.schemaVersion >= 1
      ? record.schemaVersion
      : 1;

  while (version < CURRENT_SCHEMA_VERSION) {
    state = MIGRATIONS[version]?.(state) ?? state;
    const migrated = objectRecord(state);
    if (!migrated) return state;
    version += 1;
    state = { ...migrated, schemaVersion: version };
  }
  return normalizeContent(state);
}

/** Seed energy clocks at zero and untouched weekly stock at its full cap. */
export function seedMissingRegenSnapshots(state: AppState, takenAt: number, createId: () => string): AppState {
  const resourcesWithSnapshots = new Set(state.snapshots.map((snapshot) => snapshot.resourceId));
  const seeded: Snapshot[] = [];

  for (const resource of state.resources) {
    const kind = effectiveResourceKind(resource);
    if (resource.deleted || (kind !== 'regen' && kind !== 'weekly') || resourcesWithSnapshots.has(resource.id)) {
      continue;
    }
    seeded.push({
      id: createId(),
      resourceId: resource.id,
      value: kind === 'weekly' ? resource.cap : 0,
      takenAt,
      provenance: { kind: 'estimate', observedAt: takenAt, importedAt: takenAt },
    });
    resourcesWithSnapshots.add(resource.id);
  }

  return seeded.length > 0 ? { ...state, snapshots: [...state.snapshots, ...seeded] } : state;
}
