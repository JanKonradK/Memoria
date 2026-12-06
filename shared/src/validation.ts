import { z } from 'zod';
import { IANAZone } from 'luxon';
import type { AppState } from './types';
import { GamePitySchema } from './pity';
import { GameSavingsSchema } from './savings';
import {
  CURRENT_SCHEMA_VERSION,
  GAME_IMAGE_PATTERN,
  MAX_ACHIEVEMENT_ENTRIES,
  MAX_ACHIEVEMENT_LEDGERS,
  MAX_GAME_IMAGE_LENGTH,
} from './types';
import { ACHIEVEMENT_ID_PATTERN, achievementLedgerId } from './achievements';

// Browser CSP forbids code generation. Skip Zod's new Function probe instead
// of causing a CSP violation before its interpreter fallback takes over.
if ('document' in globalThis) z.config({ jitless: true });

const id = z.string().min(1).max(160);
const shortText = z.string().max(500);
const longText = z.string().max(20_000);
/**
 * A point in time with no constraint on direction. Correct for fields that are
 * SUPPOSED to be in the future — event windows, reminder due dates, a running
 * timer's end — so this must stay unbounded above.
 */
const timestamp = z.number().int().nonnegative();

/**
 * Five minutes absorbs ordinary device/NTP skew and a slow round trip without
 * letting a bad wall clock suppress real edits or freeze energy for hours.
 */
export const FUTURE_CLOCK_SKEW_TOLERANCE_MS = 5 * 60_000;

/**
 * CLAMP, do not reject.
 *
 * Rejecting looks safer and is worse. `mutate` stamps every edit with the local
 * clock, so a device running more than the tolerance fast stamps everything
 * ahead of SERVER time — and a refine here would make the Worker reject that
 * user's entire document on every sync attempt, forever, with no recovery path
 * short of fixing their OS clock. That trades "one row wins merges it should not"
 * for "this account cannot sync at all".
 *
 * A poisoned LWW clock is reset to zero rather than "now": clamping it to the
 * upper tolerance would still let it beat sane rows. Snapshot time can safely
 * become now because it orders readings rather than resolving edits.
 */
const syncClock = timestamp.transform((value) => (value > Date.now() + FUTURE_CLOCK_SKEW_TOLERANCE_MS ? 0 : value));

export const HlcSchema = z.object({
  wall: z
    .number()
    .int()
    .nonnegative()
    .max(Number.MAX_SAFE_INTEGER - 1),
  counter: z
    .number()
    .int()
    .nonnegative()
    .max(Number.MAX_SAFE_INTEGER - 1),
  device: z.string().min(1).max(160),
});

const finite = z.number().finite();
const syncable = {
  updatedAt: timestamp,
  hlc: HlcSchema.optional(),
  deviceId: id.optional(),
  deleted: z.boolean().optional(),
};

export const ObservationProvenanceSchema = z.object({
  kind: z.enum(['manual', 'account', 'screenshot', 'estimate']),
  provider: z.string().min(1).max(80).optional(),
  observedAt: timestamp,
  importedAt: timestamp,
  batchId: id.optional(),
});

export const RemoteFeedVersionSchema = z.object({
  generatedAt: z.iso
    .datetime({ offset: true })
    .refine(
      (value) => Date.parse(value) <= Date.now() + FUTURE_CLOCK_SKEW_TOLERANCE_MS,
      'The calendar publication time is in the future.',
    ),
  seedUpdated: z.string().regex(/^\d{4}-\d{2}-\d{2}$/),
  revision: z.string().min(1).max(80),
  receivedAt: syncClock,
});

export const GameLayoutItemSchema = z.object({
  id: z
    .string()
    .max(180)
    .regex(/^(resource:.+|task:.+|events|quick-spend)$/),
  hidden: z.boolean().optional(),
});

export const GameCodeSchema = z.object({
  id,
  code: z.string().trim().min(1).max(80),
  rewards: z.string().max(200).optional(),
  expiresAt: timestamp.optional(),
  redeemUrl: z
    .string()
    .max(500)
    .refine((v) => v.startsWith('https://'), 'Redeem links must use https://.')
    .optional(),
  redeemed: z.boolean().optional(),
  addedAt: timestamp,
});

const game = z.object({
  ...syncable,
  id,
  name: shortText,
  presetKey: z.string().max(20).optional(),
  /** A human label like "Main EU", not a badge — bounded like `name`, not like `short`. */
  accountLabel: shortText.optional(),
  short: z.string().max(20),
  color: z.string().max(32),
  color2: z.string().max(32).optional(),
  color3: z.string().max(32).optional(),
  icon: z.string().max(64),
  image: z.string().max(MAX_GAME_IMAGE_LENGTH).regex(GAME_IMAGE_PATTERN).optional(),
  platform: z.enum(['pc', 'mobile', 'both']),
  server: z.string().max(20).optional(),
  tz: z
    .string()
    .max(100)
    .refine((zone) => IANAZone.isValidZone(zone), 'Unknown timezone.'),
  dailyResetHour: z.number().int().min(0).max(23),
  weeklyResetDay: z.number().int().min(1).max(7),
  monthlyResetDay: z.number().int().min(1).max(28),
  paused: z.boolean(),
  sort: finite,
  notes: longText.optional(),
  processNames: z.array(z.string().max(160)).max(20).optional(),
  titleFont: z.string().max(120).optional(),
  cardLayout: z.array(GameLayoutItemSchema).max(2000).optional(),
  savings: GameSavingsSchema.optional(),
  pity: GamePitySchema.optional(),
  codes: z.array(GameCodeSchema).max(200).optional(),
});

const resource = z.object({
  ...syncable,
  id,
  gameId: id,
  name: shortText,
  cap: finite.nonnegative(),
  regenMinutes: finite.nonnegative(),
  reserveCap: finite.nonnegative(),
  reserveRegenMinutes: finite.positive().optional(),
  sort: finite,
  kind: z.enum(['regen', 'weekly', 'counter']).optional(),
  reserveLabel: z.string().max(80).optional(),
});

const snapshot = z.object({
  ...syncable,
  updatedAt: timestamp.optional(),
  id,
  resourceId: id,
  value: finite.nonnegative(),
  takenAt: timestamp,
  reserve: finite.nonnegative().optional(),
  provenance: ObservationProvenanceSchema.optional(),
});

const task = z.object({
  ...syncable,
  id,
  gameId: id,
  name: shortText,
  cadence: z.enum(['daily', 'weekly', 'monthly', 'custom']),
  intervalDays: finite.positive(),
  anchorAt: timestamp,
  sort: finite,
  mode: z.enum(['check', 'timer', 'count']).optional(),
  timerDurationMinutes: finite.positive().optional(),
  timerStepMinutes: finite.positive().optional(),
  timerEndsAt: timestamp.nullable().optional(),
  countTarget: finite.positive().max(365).optional(),
  timelineLinked: z.boolean().optional(),
  timelineMatch: z.string().max(120).optional(),
  presetTaskKey: z.string().max(80).optional(),
  core: z.boolean().optional(),
});

const completion = z.object({
  ...syncable,
  id,
  taskId: id,
  periodKey: z.string().max(80),
  done: z.boolean(),
  countDone: finite.nonnegative().optional(),
  provenance: ObservationProvenanceSchema.optional(),
});

const event = z.object({
  ...syncable,
  id,
  gameId: id,
  name: shortText,
  type: z.enum(['banner', 'event', 'cycle', 'maintenance', 'livestream', 'custom']),
  category: z.enum(['teyvat', 'miliastra']).optional(),
  bannerKind: z.enum(['character', 'weapon', 'support', 'memory', 'other']).optional(),
  sort: finite.optional(),
  start: timestamp,
  end: timestamp,
  dailyTouch: z.boolean(),
  reward: z.number().int().min(1).max(1_000_000).optional(),
  notify: z.boolean(),
  done: z.boolean().optional(),
  pinned: z.boolean().optional(),
  parts: z.number().int().min(1).max(60).optional(),
  partsDone: z.number().int().min(0).max(60).optional(),
  notes: longText,
  sourceKey: z.string().max(300).optional(),
  seedHash: z.string().max(64).optional(),
});

const chip = z.object({
  ...syncable,
  id,
  gameId: id,
  label: shortText,
  delta: finite,
  sort: finite,
});

const alertRule = z.object({
  ...syncable,
  id,
  gameId: id.nullable(),
  type: z.enum(['energy_cap', 'daily_undone', 'weekly_undone', 'monthly_undone', 'event_end']),
  thresholdMinutes: finite.nonnegative(),
  enabled: z.boolean(),
});

const reminder = z.object({
  ...syncable,
  id,
  gameId: id.nullable(),
  message: longText,
  at: timestamp,
  repeatDays: z.number().int().min(1).max(365).optional(),
  style: z.enum(['silent', 'gentle', 'standard', 'alarm']).optional(),
});

const questMark = z.object({
  ...syncable,
  id: z.string().min(1).max(400),
  gameId: id,
  questId: id,
  partId: id.optional(),
  state: z.enum(['done', 'partial', 'skipped']),
});

/** A tree node reference (see NodeRef in actions.ts). */
const nodeRef = z.string().min(1).max(400);

const customQuest = z.object({
  ...syncable,
  id,
  gameId: id,
  title: z.string().min(1).max(300),
  kind: z.enum(['main', 'story', 'world', 'side', 'event']),
  series: z.string().max(200).optional(),
  characters: z.array(z.string().min(1).max(100)).max(40).optional(),
  parts: z
    .array(z.object({ id, title: z.string().min(1).max(300) }))
    .max(200)
    .optional(),
  notes: longText.optional(),
  parentRef: nodeRef.optional(),
  nodeKind: z.enum(['group', 'task']).optional(),
  parentTitle: z.string().max(300).optional(),
});

const notificationStyle = z.enum(['silent', 'gentle', 'standard', 'alarm']);

const settings = z.object({
  ...syncable,
  quietStart: z.number().int().min(0).max(1439).nullable(),
  quietEnd: z.number().int().min(0).max(1439).nullable(),
  quietHoursChosen: z.boolean().optional(),
  localTz: z
    .string()
    .min(1)
    .max(100)
    .refine((zone) => IANAZone.isValidZone(zone), 'Unknown timezone.'),
  sleepHours: finite.min(1).max(24),
  digestAt: z.number().int().min(0).max(1439).nullable().optional(),
  notificationStyles: z
    .partialRecord(z.enum(['daily', 'weekly', 'monthly', 'event', 'energy', 'reminder', 'digest']), notificationStyle)
    .optional(),
  alarmTone: z.enum(['classic', 'pulse', 'chime', 'ring']).optional(),
  alarmFreeWindows: z
    .array(
      z.object({
        id: z.string().min(1).max(40),
        label: z.string().max(40),
        start: z.number().int().min(0).max(1439),
        end: z.number().int().min(0).max(1439),
        days: z.array(z.number().int().min(1).max(7)).min(1).max(7),
      }),
    )
    .max(12)
    .optional(),
  /** A SEED_UPDATED stamp: YYYY-MM-DD, or absent. */
  seedImportedVersion: z
    .string()
    .regex(/^\d{4}-\d{2}-\d{2}$/)
    .optional(),
  remoteFeedVersion: RemoteFeedVersionSchema.optional(),
  /** Catch-up digests read, per game preset: `digestId@revision` keys. */
  catchUpSeen: z.record(z.string().min(1).max(40), z.array(z.string().min(1).max(80)).max(200)).optional(),
  fieldHlc: z.record(z.string(), HlcSchema).optional(),
  fieldUpdatedAt: z.record(z.string(), syncClock).optional(),
});

const note = z.object({
  ...syncable,
  id,
  gameId: id.nullable(),
  title: z.string().max(300),
  body: longText,
  color: z.enum(['game', 'red', 'amber', 'green', 'blue', 'violet', 'pink']).optional(),
  pinned: z.boolean().optional(),
  sort: finite,
  attachRef: nodeRef.optional(),
});

export const AchievementKeySchema = z
  .string()
  .regex(ACHIEVEMENT_ID_PATTERN)
  .refine((key) => key !== '__proto__', 'Reserved achievement id.');
export const AchievementEntrySchema = z.tuple([
  z.union([z.literal(0), z.literal(1), z.literal(2), z.literal(3)]),
  HlcSchema.shape.wall,
  HlcSchema.shape.counter,
  HlcSchema.shape.device,
]);

const achievementLedger = z
  .object({
    ...syncable,
    id: z.string().min(1).max(200),
    gameId: id,
    e: z
      .record(AchievementKeySchema, AchievementEntrySchema)
      .refine(
        (entries) => Object.keys(entries).length <= MAX_ACHIEVEMENT_ENTRIES,
        `An achievement ledger holds at most ${MAX_ACHIEVEMENT_ENTRIES} entries.`,
      ),
  })
  .refine((ledger) => ledger.id === achievementLedgerId(ledger.gameId), 'An achievement ledger id names its game.');

export const APP_STATE_COLLECTION_LIMITS = {
  games: 100,
  resources: 1_000,
  snapshots: 20_000,
  tasks: 2_000,
  completions: 50_000,
  events: 10_000,
  chips: 1_000,
  alertRules: 2_000,
  reminders: 5_000,
  questMarks: 80_000,
  customQuests: 2_000,
  notes: 2_000,
  achievementLedgers: MAX_ACHIEVEMENT_LEDGERS,
} as const;

export const AppStateSchema = z.object({
  schemaVersion: z.number().int().min(1).max(CURRENT_SCHEMA_VERSION).default(CURRENT_SCHEMA_VERSION),
  games: z.array(game).max(APP_STATE_COLLECTION_LIMITS.games),
  resources: z.array(resource).max(APP_STATE_COLLECTION_LIMITS.resources),
  snapshots: z.array(snapshot).max(APP_STATE_COLLECTION_LIMITS.snapshots),
  tasks: z.array(task).max(APP_STATE_COLLECTION_LIMITS.tasks),
  completions: z.array(completion).max(APP_STATE_COLLECTION_LIMITS.completions),
  events: z.array(event).max(APP_STATE_COLLECTION_LIMITS.events),
  chips: z.array(chip).max(APP_STATE_COLLECTION_LIMITS.chips),
  alertRules: z.array(alertRule).max(APP_STATE_COLLECTION_LIMITS.alertRules),
  reminders: z.array(reminder).max(APP_STATE_COLLECTION_LIMITS.reminders),
  questMarks: z.array(questMark).max(APP_STATE_COLLECTION_LIMITS.questMarks).default([]),
  customQuests: z.array(customQuest).max(APP_STATE_COLLECTION_LIMITS.customQuests).default([]),
  notes: z.array(note).max(APP_STATE_COLLECTION_LIMITS.notes).default([]),
  achievementLedgers: z.array(achievementLedger).max(APP_STATE_COLLECTION_LIMITS.achievementLedgers).default([]),
  settings,
});

export function parseAppState(input: unknown): AppState {
  return AppStateSchema.parse(input) as AppState;
}

export function safeParseAppState(
  input: unknown,
): { success: true; data: AppState } | { success: false; error: string } {
  const result = AppStateSchema.safeParse(input);
  if (result.success) return { success: true, data: result.data as AppState };
  return { success: false, error: result.error.issues.map((issue) => issue.message).join('; ') };
}
