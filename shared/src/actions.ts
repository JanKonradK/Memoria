import { z } from 'zod';
import { completionId } from './checklist';
import { latestSnapshots, projectEnergy } from './energy';
import { eventProgress, type EventProgress } from './event-parts';
import { achievementCode, achievementCodeState, achievementLedgerId, entryClock } from './achievements';
import { UNKNOWN_DEVICE, compareHlc, recordHlc, tickHlc } from './hlc';
import { CUSTOM_QUEST_PREFIX, QUEST_ID_PATTERN, questMarkId } from './quests';
import { effectiveResourceKind } from './tracking';
import type {
  AchievementLedger,
  AppState,
  Completion,
  GameEvent,
  ObservationProvenance,
  QuestMark,
  QuestState,
  Snapshot,
} from './types';

/**
 * The shared action registry: every user act that more than one surface can
 * trigger (the app, the tray, a widget, the command palette, a replay of the
 * phone's queue on the PC) as one pure function of the state.
 *
 * Actions say what the result is, never "toggle" or "next", so applying one
 * twice, or on two devices, ends in the same state. Handlers only set
 * `updatedAt`; the store's `stampChanges` adds the HLC afterwards, as it does
 * for every other write.
 */

/** Where an action came from, for sync hints, streak filtering and OCR trust. */
export type Via = 'ui' | 'action' | 'widget' | 'ocr' | 'connector' | 'import' | 'bulk' | 'infer';
export const VIAS: readonly Via[] = ['ui', 'action', 'widget', 'ocr', 'connector', 'import', 'bulk', 'infer'];

export interface ActionProvenance {
  via: Via;
  /** When the source observed it (a screenshot's time); defaults to `now`. */
  observedAt?: number;
  /** A short adapter name for imports and connectors, never a secret. */
  provider?: string;
}

export interface ActionContext extends ActionProvenance {
  now: number;
  /** Id for rows the action creates (snapshots). */
  makeId: () => string;
  /** This device, for the clock of achievement entries; `stampChanges` restamps them with the action's clock. */
  device?: string;
}

/**
 * A node of the to-do tree, as a string:
 * - `archon-ch7-act5` a catalog quest, `archon-ch7-act5|2` one of its parts
 * - `my:<id>` a custom quest (and `my:<id>|<part>`)
 * - `ev:<sourceKey>` a feed or imported event, `ev:id:<eventId>` one without a source
 * - `ser:<slug>` a series, `ach:<id>` an achievement, `u:<id>` a user group
 */
export type NodeRef = string;

export type ParsedNodeRef =
  | { kind: 'quest'; questId: string; partId?: string }
  | { kind: 'custom'; questId: string; partId?: string }
  | { kind: 'event'; sourceKey: string }
  | { kind: 'eventId'; eventId: string }
  | { kind: 'series'; slug: string }
  | { kind: 'achievement'; id: string }
  | { kind: 'user'; id: string };

/** Quest-mark ids allow 160 characters; a ref that cannot fit is not markable. */
const MAX_MARK_QUEST_ID = 160;
const PART_ID = /^[^|]{1,60}$/;
const SIMPLE_ID = /^[^|\s]{1,120}$/;

export function parseNodeRef(ref: string): ParsedNodeRef | null {
  if (typeof ref !== 'string' || !ref || ref.length > 400) return null;
  if (ref.startsWith('ev:id:')) {
    const eventId = ref.slice(6);
    return SIMPLE_ID.test(eventId) ? { kind: 'eventId', eventId } : null;
  }
  if (ref.startsWith('ev:')) {
    const sourceKey = ref.slice(3);
    return sourceKey && sourceKey.length <= 300 && !sourceKey.includes('|') ? { kind: 'event', sourceKey } : null;
  }
  for (const [prefix, kind] of [
    ['ser:', 'series'],
    ['ach:', 'achievement'],
    ['u:', 'user'],
  ] as const) {
    if (!ref.startsWith(prefix)) continue;
    const value = ref.slice(prefix.length);
    if (!SIMPLE_ID.test(value)) return null;
    return kind === 'series' ? { kind, slug: value } : { kind, id: value };
  }
  const [quest, part, extra] = ref.split('|');
  if (extra != null || quest == null || (part != null && !PART_ID.test(part))) return null;
  const partId = part != null ? { partId: part } : {};
  if (quest.startsWith(CUSTOM_QUEST_PREFIX)) {
    return SIMPLE_ID.test(quest.slice(CUSTOM_QUEST_PREFIX.length))
      ? { kind: 'custom', questId: quest, ...partId }
      : null;
  }
  return QUEST_ID_PATTERN.test(quest) ? { kind: 'quest', questId: quest, ...partId } : null;
}

/** The ref an event's mark is stored under: its source when it has one. */
export function eventRef(event: Pick<GameEvent, 'id' | 'sourceKey'>): NodeRef {
  const bySource = event.sourceKey ? `ev:${event.sourceKey}` : null;
  return bySource && markTarget(bySource) ? bySource : `ev:id:${event.id}`;
}

/**
 * Where a ref's mark lives in `questMarks`. Achievements live in their ledger
 * (see applyMarks) and user groups are derived, so neither has a target here.
 */
export function markTarget(ref: NodeRef): { questId: string; partId?: string } | null {
  const parsed = parseNodeRef(ref);
  if (!parsed) return null;
  switch (parsed.kind) {
    case 'quest':
    case 'custom':
      return { questId: parsed.questId, ...(parsed.partId != null ? { partId: parsed.partId } : {}) };
    case 'event':
    case 'eventId':
    case 'series':
      return ref.length <= MAX_MARK_QUEST_ID ? { questId: ref } : null;
    default:
      return null;
  }
}

// ── Actions ────────────────────────────────────────────────────────────────

const ref = z.string().min(1).max(400);
const questState = z.enum(['done', 'partial', 'skipped']).nullable();
const entityId = z.string().min(1).max(160);
const MAX_MARKS_PER_ACTION = 5000;

export const AppActionSchema = z.discriminatedUnion('kind', [
  z.object({ kind: z.literal('track.mark'), gameId: entityId, ref, state: questState }),
  z.object({
    kind: z.literal('track.markMany'),
    gameId: entityId,
    marks: z.array(z.object({ ref, state: questState })).max(MAX_MARKS_PER_ACTION),
  }),
  z.object({
    kind: z.literal('energy.set'),
    resourceId: entityId,
    value: z.number().finite(),
    reserve: z.number().finite().optional(),
  }),
  z.object({
    kind: z.literal('energy.spend'),
    resourceId: entityId,
    amount: z.number().finite().positive(),
    /** One id per press, so a replayed spend is not spent twice. */
    opId: z.string().min(1).max(80),
  }),
  z.object({
    kind: z.literal('daily.complete'),
    taskId: entityId,
    periodKey: z.string().min(1).max(80),
    done: z.boolean(),
  }),
  z.object({ kind: z.literal('code.redeem'), gameId: entityId, codeId: entityId, redeemed: z.boolean() }),
]);

export type AppAction = z.infer<typeof AppActionSchema>;
export type AppActionKind = AppAction['kind'];
type Collection = Exclude<keyof AppState, 'schemaVersion'>;

export interface ActionResult {
  state: AppState;
  /** Collections whose array or object changed; empty when the action was a no-op. */
  changedCollections: Collection[];
  /** The action that puts back what this one changed. Absent on a no-op. */
  undoAction?: AppAction;
}

export type ActionSurface = 'app' | 'palette' | 'tray' | 'widget' | 'quickcard' | 'toast';

export interface ActionSpec {
  kind: AppActionKind;
  label: string;
  /** Words the command palette also matches. */
  aliases: readonly string[];
  surfaces: readonly ActionSurface[];
  /** 'bulk' asks before applying past the confirm threshold; 'low' never asks. */
  risk: 'low' | 'bulk';
}

export const ACTION_SPECS: Readonly<Record<AppActionKind, ActionSpec>> = {
  'track.mark': {
    kind: 'track.mark',
    label: 'Mark',
    aliases: ['done', 'tick', 'check', 'skip', 'partial'],
    surfaces: ['app', 'palette', 'toast'],
    risk: 'low',
  },
  'track.markMany': {
    kind: 'track.markMany',
    label: 'Mark several',
    aliases: ['bulk', 'catch up', 'mark all'],
    surfaces: ['app', 'palette', 'toast'],
    risk: 'bulk',
  },
  'energy.set': {
    kind: 'energy.set',
    label: 'Set energy',
    aliases: ['resin', 'trailblaze power', 'battery', 'waveplates', 'stamina'],
    surfaces: ['app', 'palette', 'quickcard'],
    risk: 'low',
  },
  'energy.spend': {
    kind: 'energy.spend',
    label: 'Spend energy',
    aliases: ['use', 'domain', 'run'],
    surfaces: ['app', 'palette', 'tray', 'widget', 'quickcard'],
    risk: 'low',
  },
  'daily.complete': {
    kind: 'daily.complete',
    label: 'Complete daily',
    aliases: ['daily', 'commission', 'tick'],
    surfaces: ['app', 'palette', 'tray', 'widget', 'quickcard'],
    risk: 'low',
  },
  'code.redeem': {
    kind: 'code.redeem',
    label: 'Mark code redeemed',
    aliases: ['code', 'redeem', 'gift'],
    surfaces: ['app', 'palette', 'toast'],
    risk: 'low',
  },
};

/** Marks past this many ask first (the tree's fan-out rule: `N − 1 > 50`). */
export const BULK_CONFIRM_THRESHOLD = 50;

const unchanged = (state: AppState): ActionResult => ({ state, changedCollections: [] });

function observation(ctx: ActionContext): ObservationProvenance {
  const kind = ctx.via === 'ocr' ? 'screenshot' : ctx.via === 'connector' ? 'account' : 'manual';
  return {
    kind,
    ...(ctx.provider ? { provider: ctx.provider } : {}),
    observedAt: Math.min(ctx.now, ctx.observedAt ?? ctx.now),
    importedAt: ctx.now,
  };
}

// ── track.mark / track.markMany ───────────────────────────────────────────

function applyMarks(
  state: AppState,
  gameId: string,
  marks: readonly { ref: NodeRef; state: QuestState | null }[],
  ctx: ActionContext,
): ActionResult {
  const byId = new Map(state.questMarks.map((mark) => [mark.id, mark]));
  const undo: { ref: NodeRef; state: QuestState | null }[] = [];
  const touched = new Set<string>();
  const ledgerId = achievementLedgerId(gameId);
  const existingLedger = (state.achievementLedgers ?? []).find((ledger) => ledger.id === ledgerId);
  let entries: AchievementLedger['e'] | null = null;
  for (const { ref: markRef, state: next } of marks) {
    const parsed = parseNodeRef(markRef);
    if (parsed?.kind === 'achievement') {
      const current: AchievementLedger['e'] = entries ?? existingLedger?.e ?? {};
      const entry = Object.prototype.hasOwnProperty.call(current, parsed.id) ? current[parsed.id] : undefined;
      const live = entry && !existingLedger?.deleted ? achievementCodeState(entry[0]) : null;
      if (live === next) continue;
      const key = `ach|${parsed.id}`;
      if (!touched.has(key)) undo.push({ ref: markRef, state: live });
      touched.add(key);
      const clock = tickHlc(ctx.device ?? UNKNOWN_DEVICE, ctx.now, ...(entry ? [entryClock(entry)] : []));
      entries = { ...current, [parsed.id]: [achievementCode(next), clock.wall, clock.counter, clock.device] };
      continue;
    }
    const target = markTarget(markRef);
    if (!target) continue;
    const id = questMarkId(gameId, target.questId, target.partId);
    const existing = byId.get(id);
    const live = existing && !existing.deleted ? existing.state : null;
    if (live === next) continue;
    // The first write to a row in this action is the one undo restores.
    if (!touched.has(id)) undo.push({ ref: markRef, state: live });
    touched.add(id);
    if (next == null) byId.set(id, { ...existing!, deleted: true, updatedAt: ctx.now });
    else {
      const row: QuestMark = {
        id,
        gameId,
        questId: target.questId,
        ...(target.partId != null ? { partId: target.partId } : {}),
        state: next,
        updatedAt: ctx.now,
      };
      byId.set(id, row);
    }
  }
  if (!touched.size) return unchanged(state);
  const changedCollections: Collection[] = [];
  let next = state;
  if ([...touched].some((key) => !key.startsWith('ach|'))) {
    next = { ...next, questMarks: [...byId.values()] };
    changedCollections.push('questMarks');
  }
  if (entries) {
    const ledger: AchievementLedger = {
      ...(existingLedger ?? {}),
      id: ledgerId,
      gameId,
      e: entries,
      updatedAt: ctx.now,
    };
    // Marking again revives a deleted ledger, as a mark revives a cleared row.
    delete ledger.deleted;
    next = {
      ...next,
      achievementLedgers: existingLedger
        ? next.achievementLedgers.map((row) => (row.id === ledgerId ? ledger : row))
        : [...(next.achievementLedgers ?? []), ledger],
    };
    changedCollections.push('achievementLedgers');
  }
  return {
    state: next,
    changedCollections,
    undoAction:
      undo.length === 1
        ? { kind: 'track.mark', gameId, ref: undo[0]!.ref, state: undo[0]!.state }
        : { kind: 'track.markMany', gameId, marks: undo },
  };
}

// ── energy.set / energy.spend ─────────────────────────────────────────────

/** Readings kept per resource; matches the store and connector imports. */
const SNAPSHOTS_KEPT = 200;

function recordSnapshot(
  state: AppState,
  reading: Omit<Snapshot, 'takenAt'>,
  at: number,
  takenAtOverride?: number,
): AppState {
  const mine = state.snapshots.filter((snapshot) => snapshot.resourceId === reading.resourceId);
  mine.sort((a, b) => b.takenAt - a.takenAt);
  // A new reading must win even when an earlier one has the same timestamp.
  const prevTakenAt = mine.find((item) => item.provenance?.kind !== 'estimate')?.takenAt ?? 0;
  const snapshot: Snapshot = { ...reading, takenAt: Math.max(takenAtOverride ?? at, prevTakenAt + 1) };
  const keep = new Set(mine.slice(0, SNAPSHOTS_KEPT - 1).map((item) => item.id));
  return {
    ...state,
    snapshots: [
      ...state.snapshots.filter((item) => item.resourceId !== reading.resourceId || keep.has(item.id)),
      snapshot,
    ],
  };
}

function currentEnergy(state: AppState, resourceId: string, at: number) {
  const res = state.resources.find((item) => item.id === resourceId && !item.deleted);
  if (!res) return null;
  const game = state.games.find((item) => item.id === res.gameId);
  const snap = latestSnapshots(state.snapshots).get(resourceId);
  return { res, snap, proj: projectEnergy(res, snap, at, game) };
}

function energyUndo(resourceId: string, value: number, reserve: number | undefined): AppAction {
  return { kind: 'energy.set', resourceId, value, ...(reserve != null ? { reserve } : {}) };
}

function setEnergy(
  state: AppState,
  action: Extract<AppAction, { kind: 'energy.set' }>,
  ctx: ActionContext,
): ActionResult {
  const current = currentEnergy(state, action.resourceId, ctx.now);
  if (!current) return unchanged(state);
  const { res, snap, proj } = current;
  const value = Math.min(res.cap, Math.max(0, Math.round(action.value)));
  // A reading of the main bar alone says nothing about the reserve, so the
  // reserve carries over as projected.
  const rawReserve = action.reserve ?? (res.reserveCap > 0 ? (proj.reserve ?? snap?.reserve) : undefined);
  const reserve =
    rawReserve != null && res.reserveCap > 0
      ? Math.min(res.reserveCap, Math.max(0, Math.round(rawReserve)))
      : undefined;
  const provenance = observation(ctx);
  // A screenshot or account reading dates from when it was seen, not from now.
  const takenAt = provenance.kind !== 'manual' ? provenance.observedAt : undefined;
  const next = recordSnapshot(
    state,
    {
      id: ctx.makeId(),
      resourceId: res.id,
      value,
      ...(reserve != null ? { reserve } : {}),
      provenance,
      updatedAt: ctx.now,
    },
    ctx.now,
    takenAt,
  );
  return {
    state: next,
    changedCollections: ['snapshots'],
    undoAction: energyUndo(res.id, Math.floor(proj.value), proj.reserve ?? snap?.reserve),
  };
}

function spendEnergy(
  state: AppState,
  action: Extract<AppAction, { kind: 'energy.spend' }>,
  ctx: ActionContext,
): ActionResult {
  const snapshotId = `op:${action.opId}`;
  // Already applied (a replay of the same press): nothing to spend again.
  if (state.snapshots.some((item) => item.id === snapshotId)) return unchanged(state);
  const current = currentEnergy(state, action.resourceId, ctx.now);
  if (!current) return unchanged(state);
  const { res, snap, proj } = current;
  const value = Math.max(0, Math.min(res.cap, proj.value - Math.round(action.amount)));
  // Keep the projected reserve: it grows while the bar is capped, and a spend must not roll it back.
  const rawReserve = res.reserveCap > 0 ? (proj.reserve ?? snap?.reserve) : undefined;
  const reserve = rawReserve != null ? Math.min(res.reserveCap, Math.max(0, Math.round(rawReserve))) : undefined;
  // Keep the point in progress: spending must not restart the partial regen tick.
  let takenAt: number | undefined;
  if (effectiveResourceKind(res) === 'regen' && res.regenMinutes > 0 && snap && proj.value < res.cap) {
    const fraction = proj.precise - Math.floor(proj.precise);
    if (fraction > 1e-6 && fraction < 1 - 1e-6) takenAt = ctx.now - Math.round(fraction * res.regenMinutes * 60_000);
  }
  const next = recordSnapshot(
    state,
    {
      id: snapshotId,
      resourceId: res.id,
      value,
      ...(reserve != null ? { reserve } : {}),
      provenance: observation(ctx),
      updatedAt: ctx.now,
    },
    ctx.now,
    takenAt,
  );
  return {
    state: next,
    changedCollections: ['snapshots'],
    undoAction: energyUndo(res.id, proj.value, reserve),
  };
}

// ── daily.complete / code.redeem ──────────────────────────────────────────

function completeDaily(
  state: AppState,
  action: Extract<AppAction, { kind: 'daily.complete' }>,
  ctx: ActionContext,
): ActionResult {
  if (!state.tasks.some((task) => task.id === action.taskId && !task.deleted)) return unchanged(state);
  const id = completionId(action.taskId, action.periodKey);
  const existing = state.completions.find((row) => row.id === id);
  const wasDone = existing != null && !existing.deleted && existing.done;
  if (wasDone === action.done) return unchanged(state);
  const row: Completion = {
    // Count progress stays; a cleared row comes back to life.
    ...(existing?.countDone != null ? { countDone: existing.countDone } : {}),
    id,
    taskId: action.taskId,
    periodKey: action.periodKey,
    done: action.done,
    updatedAt: ctx.now,
    provenance: observation(ctx),
  };
  return {
    state: {
      ...state,
      completions: existing
        ? state.completions.map((item) => (item.id === id ? row : item))
        : [...state.completions, row],
    },
    changedCollections: ['completions'],
    undoAction: { ...action, done: wasDone },
  };
}

function redeemCode(
  state: AppState,
  action: Extract<AppAction, { kind: 'code.redeem' }>,
  ctx: ActionContext,
): ActionResult {
  const game = state.games.find((item) => item.id === action.gameId && !item.deleted);
  const code = game?.codes?.find((item) => item.id === action.codeId);
  if (!game || !code || Boolean(code.redeemed) === action.redeemed) return unchanged(state);
  const codes = game.codes!.map((item) => (item.id === action.codeId ? { ...item, redeemed: action.redeemed } : item));
  return {
    state: {
      ...state,
      games: state.games.map((item) => (item.id === game.id ? { ...item, codes, updatedAt: ctx.now } : item)),
    },
    changedCollections: ['games'],
    undoAction: { ...action, redeemed: !action.redeemed },
  };
}

/** Applies one action. Pure: the same state, action and context give the same result. */
export function applyAction(state: AppState, action: AppAction, ctx: ActionContext): ActionResult {
  switch (action.kind) {
    case 'track.mark':
      return applyMarks(state, action.gameId, [{ ref: action.ref, state: action.state }], ctx);
    case 'track.markMany':
      return applyMarks(state, action.gameId, action.marks, ctx);
    case 'energy.set':
      return setEnergy(state, action, ctx);
    case 'energy.spend':
      return spendEnergy(state, action, ctx);
    case 'daily.complete':
      return completeDaily(state, action, ctx);
    case 'code.redeem':
      return redeemCode(state, action, ctx);
  }
}

// ── Event status ──────────────────────────────────────────────────────────

/** The newer of the event's two possible mark rows, live or cleared; undefined when it has none. */
export function eventMark(
  state: Pick<AppState, 'questMarks'>,
  event: Pick<GameEvent, 'id' | 'gameId' | 'sourceKey'>,
): QuestMark | undefined {
  const ids = new Set([questMarkId(event.gameId, `ev:id:${event.id}`)]);
  if (event.sourceKey) ids.add(questMarkId(event.gameId, `ev:${event.sourceKey}`));
  let newest: QuestMark | undefined;
  // Partial states (older callers, test fixtures) may carry no marks yet.
  for (const mark of state.questMarks ?? []) {
    if (!ids.has(mark.id)) continue;
    if (!newest || compareHlc(recordHlc(mark), recordHlc(newest)) > 0) newest = mark;
  }
  return newest;
}

/**
 * Whether an event is done. A mark (`ev:<sourceKey>` or `ev:id:<id>`) is the
 * authority once one exists, and a cleared mark reads as not started; without
 * any mark, the event row's legacy `done` / `partsDone` decide. Skipped reads
 * as not started: it was never completed.
 */
export function eventStatus(
  state: Pick<AppState, 'questMarks'>,
  event: Pick<GameEvent, 'id' | 'gameId' | 'sourceKey' | 'done' | 'partsDone'>,
): EventProgress {
  const mark = eventMark(state, event);
  if (!mark) return eventProgress(event);
  if (mark.deleted) return 'none';
  return mark.state === 'done' ? 'done' : mark.state === 'partial' ? 'partial' : 'none';
}
