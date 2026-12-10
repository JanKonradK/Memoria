import {
  completionId,
  defaultRedeemUrl,
  effectiveTimerDurationMinutes,
  MAX_CODE_LENGTH,
  missingPresetTasks,
  presetForGame,
  presetTaskAnchor,
  seedMissingRegenSnapshots,
  type AppState,
  type Game,
  type GameCode,
  type GamePreset,
  type Resource,
  type Task,
} from '@memoria/shared';
import { uid } from '../util';
import { seedBundledEvents } from './events';
import { manualCompletion, now, patchIn, tombstone, upsert } from './helpers';

/** Most codes one game keeps; matches GameSchema. */
const MAX_GAME_CODES = 200;

export interface GameCodeEntry {
  code: string;
  rewards?: string;
  expiresAt?: number;
  redeemUrl?: string;
}

export interface GamePresetOverrides {
  tz?: string;
  server?: string;
  capOverrides?: Record<number, number>;
  name?: string;
  short?: string;
  accountLabel?: string;
}

/** Used for both new accounts and missing routines on existing accounts. */
export function tasksFromPreset(tasks: GamePreset['tasks'], gameId: string, at: number, sortBase = 0): Task[] {
  return tasks.map((task, index) => ({
    id: uid(),
    gameId,
    name: task.name,
    cadence: task.cadence,
    intervalDays: task.intervalDays ?? 1,
    anchorAt: presetTaskAnchor(task, at),
    mode: task.mode ?? 'check',
    ...(task.timerDurationMinutes !== undefined ? { timerDurationMinutes: task.timerDurationMinutes } : {}),
    ...(task.timerStepMinutes !== undefined ? { timerStepMinutes: task.timerStepMinutes } : {}),
    ...(task.countTarget !== undefined ? { countTarget: task.countTarget } : {}),
    ...(task.mode === 'timer' ? { timerEndsAt: null } : {}),
    ...(task.core !== undefined ? { core: task.core } : {}),
    ...(task.timelineLinked !== undefined ? { timelineLinked: task.timelineLinked } : {}),
    ...(task.key !== undefined ? { presetTaskKey: task.key } : {}),
    sort: sortBase + index,
    updatedAt: at,
  }));
}

export function addGameFromPresetState(
  s: AppState,
  gameId: string,
  preset: GamePreset,
  over: GamePresetOverrides,
  t: number,
): AppState {
  const maxSort = Math.max(0, ...s.games.map((g) => g.sort + 1));
  const game: Game = {
    id: gameId,
    name: over.name ?? preset.name,
    presetKey: preset.key,
    accountLabel: over.accountLabel,
    short: over.short ?? preset.short,
    color: preset.color,
    color2: preset.color2,
    // The accent, which was dropped here for as long as this function has
    // existed. `gameRim` PREFERS the accent — it is the badge edge and the
    // card rim, the two things a user picks a game out of a rail by — so
    // every preset game fell back to its secondary and Genshin's navy
    // `#2f4078` never reached a pixel. Seven of the nine presets ship an
    // accent that differs from their secondary. It also kept `sameTrio` in
    // resolveGameIdentityColors from ever matching a game to its own preset.
    color3: preset.color3,
    titleFont: preset.titleFont,
    icon: preset.icon,
    platform: preset.platform,
    server: over.server,
    tz: over.tz ?? preset.tz,
    dailyResetHour: preset.dailyResetHour,
    weeklyResetDay: preset.weeklyResetDay,
    monthlyResetDay: preset.monthlyResetDay,
    paused: false,
    sort: maxSort,
    notes: preset.notes,
    processNames: preset.processNames,
    updatedAt: t,
  };
  const resources: Resource[] = preset.resources.map((r, i) => ({
    id: uid(),
    gameId,
    name: r.name,
    cap: over.capOverrides?.[i] ?? r.cap,
    regenMinutes: r.regenMinutes,
    reserveCap: r.reserveCap,
    reserveRegenMinutes: r.reserveRegenMinutes,
    kind: r.kind,
    reserveLabel: r.reserveLabel,
    sort: i,
    updatedAt: t,
  }));
  const tasks = tasksFromPreset(preset.tasks, gameId, t);
  const created = seedMissingRegenSnapshots(
    {
      ...s,
      games: [...s.games, game],
      resources: [...s.resources, ...resources],
      tasks: [...s.tasks, ...tasks],
      chips: [
        ...s.chips,
        ...(preset.chips ?? []).map((chip, sort) => ({ ...chip, id: uid(), gameId, sort, updatedAt: t })),
      ],
    },
    t,
    uid,
  );
  return seedBundledEvents(created, t);
}

export function addBlankGameState(s: AppState, gameId: string, name: string, t: number): AppState {
  return seedMissingRegenSnapshots(
    {
      ...s,
      games: [
        ...s.games,
        {
          id: gameId,
          name,
          short: name.slice(0, 4),
          // Brand accent, so a custom game starts on-system and the user can
          // change it to whatever that game actually looks like.
          color: '#7c5cff',
          icon: '',
          platform: 'both',
          tz: 'Etc/UTC',
          dailyResetHour: 4,
          weeklyResetDay: 1,
          monthlyResetDay: 1,
          paused: false,
          sort: Math.max(0, ...s.games.map((g) => g.sort + 1)),
          updatedAt: t,
        },
      ],
      resources: [
        ...s.resources,
        {
          id: uid(),
          gameId,
          name: 'Energy',
          cap: 100,
          regenMinutes: 6,
          reserveCap: 0,
          sort: 0,
          updatedAt: t,
        },
      ],
    },
    t,
    uid,
  );
}

export function deleteGameState(s: AppState, id: string): AppState {
  const at = now();
  const resourceIds = new Set(s.resources.filter((r) => r.gameId === id).map((r) => r.id));
  const taskIds = new Set(s.tasks.filter((t) => t.gameId === id).map((t) => t.id));
  const byGame = <T extends { gameId?: string | null }>(row: T) => row.gameId === id;
  return {
    ...s,
    games: tombstone(s.games, (g) => g.id === id, at),
    resources: tombstone(s.resources, byGame, at),
    snapshots: s.snapshots.map((reading) =>
      resourceIds.has(reading.resourceId) ? { ...reading, deleted: true } : reading,
    ),
    completions: tombstone(s.completions, (completion) => taskIds.has(completion.taskId), at),
    tasks: tombstone(s.tasks, byGame, at),
    chips: tombstone(s.chips, byGame, at),
    events: tombstone(s.events, byGame, at),
    alertRules: tombstone(s.alertRules, byGame, at),
    reminders: tombstone(s.reminders, byGame, at),
    questMarks: tombstone(s.questMarks, byGame, at),
    customQuests: tombstone(s.customQuests, byGame, at),
    notes: tombstone(s.notes, byGame, at),
  };
}

export function buildAddedGameCodes(game: Game, entries: GameCodeEntry[], addedAt: number): GameCode[] {
  const presetKey = game.presetKey ?? presetForGame(game)?.key;
  const existing = game.codes ?? [];
  const seen = new Set(existing.map((item) => item.code.toLowerCase()));
  const room = MAX_GAME_CODES - existing.length;
  const added: GameCode[] = [];
  for (const entry of entries) {
    if (added.length >= room) break;
    const code = entry.code.trim();
    if (!code || code.length > MAX_CODE_LENGTH || seen.has(code.toLowerCase())) continue;
    seen.add(code.toLowerCase());
    const rewards = entry.rewards?.trim().slice(0, 200);
    const link = entry.redeemUrl?.trim();
    const redeemUrl =
      link && link.startsWith('https://') && link.length <= 500 ? link : defaultRedeemUrl(presetKey, code);
    const expiresAt =
      entry.expiresAt !== undefined && Number.isFinite(entry.expiresAt) && entry.expiresAt > 0
        ? Math.round(entry.expiresAt)
        : undefined;
    added.push({
      id: uid(),
      code,
      addedAt,
      ...(rewards ? { rewards } : {}),
      ...(expiresAt !== undefined ? { expiresAt } : {}),
      ...(redeemUrl ? { redeemUrl } : {}),
    });
  }
  return added;
}

export function completeDailiesState(
  s: AppState,
  tasks: Array<{ taskId: string; periodKey: string; mode?: string }>,
  t: number,
): AppState {
  let completions = s.completions;
  let stateTasks = s.tasks;
  for (const item of tasks) {
    completions = upsert(completions, {
      id: completionId(item.taskId, item.periodKey),
      taskId: item.taskId,
      periodKey: item.periodKey,
      done: true,
      updatedAt: t,
    });
    // Collect-and-resend, exactly as pressing the row would.
    if (item.mode === 'timer') {
      const task = stateTasks.find((entry) => entry.id === item.taskId);
      if (task) {
        stateTasks = patchIn(
          stateTasks,
          task.id,
          {
            timerEndsAt: t + effectiveTimerDurationMinutes(task) * 60_000,
          },
          t,
        );
      }
    }
  }
  return { ...s, tasks: stateTasks, completions };
}

export function collectMissingPresetTasks(state: AppState, games: Game[], at: number): Task[] {
  const added: Task[] = [];
  for (const game of games) {
    const existing = state.tasks.filter((task) => task.gameId === game.id);
    const missing = missingPresetTasks(game, existing);
    if (missing.length === 0) continue;
    const sortBase = Math.max(0, ...existing.map((task) => task.sort + 1));
    added.push(...tasksFromPreset(missing, game.id, at, sortBase));
  }
  return added;
}

export function completeTimerTaskState(
  s: AppState,
  taskId: string,
  periodKey: string,
  timerEndsAt: number,
  t: number,
): AppState {
  return {
    ...s,
    tasks: patchIn(s.tasks, taskId, { timerEndsAt }, t),
    completions: upsert(s.completions, manualCompletion(taskId, periodKey, true, t)),
  };
}
