import {
  completionId,
  effectiveCountTarget,
  effectiveResourceKind,
  eventProgressPatch,
  latestSnapshots,
  projectEnergy,
  seedMissingRegenSnapshots,
  taskPeriodKey,
  type AppState,
  type EventProgress,
  type ObservationProvenance,
  type Resource,
  type Snapshot,
} from '@memoria/shared';
import { uid } from '../util';
import { clampInt, now, patchIn, upsert } from './helpers';

/** Matches the merge-side retention. */
const SNAPSHOTS_KEPT = 200;
const MAX_SAVINGS_AMOUNT = 100_000_000;

export interface ScreenshotReadingsInput {
  gameId: string;
  observedAt: number;
  provider: string;
  readings: Array<{ resourceId: string; value: number; reserve?: number }>;
  tasks: Array<{ taskId: string; action: 'done' | 'count'; countDone?: number }>;
  savings?: { currency?: number; tickets?: number };
  /** Endgame cycles (Spiral Abyss, Memory of Chaos…) the screenshot showed progress on. */
  events?: Array<{ eventId: string; progress: EventProgress }>;
}

/** Manual readings and resource-rule edits use the same ordering and retention. */
export function recordEnergySnapshot(
  state: AppState,
  reading: Omit<Snapshot, 'id' | 'takenAt'>,
  at: number,
  takenAtOverride?: number,
): AppState {
  const mine = state.snapshots.filter((snapshot) => snapshot.resourceId === reading.resourceId);
  mine.sort((a, b) => b.takenAt - a.takenAt);
  // A new reading must win even when a seed or earlier edit has the same timestamp.
  const prevTakenAt = mine.find((item) => item.provenance?.kind !== 'estimate')?.takenAt ?? 0;
  const snapshot: Snapshot = {
    ...reading,
    provenance: reading.provenance ?? { kind: 'manual', observedAt: at, importedAt: at },
    id: uid(),
    takenAt: Math.max(takenAtOverride ?? at, prevTakenAt + 1),
  };
  const keep = new Set(mine.slice(0, SNAPSHOTS_KEPT - 1).map((item) => item.id));
  return {
    ...state,
    snapshots: [
      ...state.snapshots.filter((item) => item.resourceId !== reading.resourceId || keep.has(item.id)),
      snapshot,
    ],
  };
}

export function upsertResourceState(s: AppState, res: Partial<Resource> & { gameId: string }): AppState {
  const existing = res.id ? s.resources.find((resource) => resource.id === res.id) : undefined;
  if (existing) {
    const updated = { ...existing, ...res, updatedAt: now() };
    const next = { ...s, resources: upsert(s.resources, updated) };
    const rulesChanged =
      effectiveResourceKind(existing) !== effectiveResourceKind(updated) ||
      existing.cap !== updated.cap ||
      existing.regenMinutes !== updated.regenMinutes ||
      existing.reserveCap !== updated.reserveCap ||
      existing.reserveRegenMinutes !== updated.reserveRegenMinutes;
    if (!rulesChanged || existing.deleted || updated.deleted) return next;
    const snapshot = latestSnapshots(s.snapshots).get(existing.id);
    if (!snapshot) return seedMissingRegenSnapshots(next, updated.updatedAt, uid);
    const game = s.games.find((item) => item.id === existing.gameId);
    // Apply the old rules until this edit, then begin the new rules from the
    // current reading. A lower cap must not discard already-held energy or reserve.
    const projection = projectEnergy(existing, snapshot, updated.updatedAt, game);
    return recordEnergySnapshot(
      next,
      {
        resourceId: existing.id,
        value: projection.value,
        reserve: projection.reserve == null ? snapshot.reserve : Math.max(projection.reserve, snapshot.reserve ?? 0),
      },
      updated.updatedAt,
    );
  }
  const item: Resource = {
    id: res.id ?? uid(),
    gameId: res.gameId,
    name: res.name ?? 'Energy',
    cap: res.cap ?? 100,
    regenMinutes: res.regenMinutes ?? 6,
    reserveCap: res.reserveCap ?? 0,
    reserveRegenMinutes: res.reserveRegenMinutes,
    kind: res.kind,
    reserveLabel: res.reserveLabel,
    sort: res.sort ?? s.resources.filter((r) => r.gameId === res.gameId).length,
    updatedAt: now(),
  };
  return seedMissingRegenSnapshots({ ...s, resources: [...s.resources, item] }, item.updatedAt, uid);
}

export function moveResourceState(s: AppState, id: string, direction: -1 | 1): AppState {
  const resource = s.resources.find((item) => item.id === id && !item.deleted);
  if (!resource) return s;
  const ordered = s.resources
    .filter((item) => item.gameId === resource.gameId && !item.deleted)
    .sort((a, b) => a.sort - b.sort);
  const index = ordered.findIndex((item) => item.id === id);
  const other = index + direction;
  if (other < 0 || other >= ordered.length) return s;
  [ordered[index], ordered[other]] = [ordered[other]!, ordered[index]!];
  const positions = new Map(ordered.map((item, position) => [item.id, position]));
  const updatedAt = now();
  return {
    ...s,
    resources: s.resources.map((item) => {
      const sort = positions.get(item.id);
      return sort == null || sort === item.sort ? item : { ...item, sort, updatedAt };
    }),
  };
}

export function applyScreenshotReadingsState(start: AppState, input: ScreenshotReadingsInput): AppState {
  const game = start.games.find((item) => item.id === input.gameId && !item.deleted);
  if (!game) return start;
  const at = now();
  const observedAt =
    Number.isFinite(input.observedAt) && input.observedAt > 0 ? Math.min(at, Math.round(input.observedAt)) : at;
  const provenance: ObservationProvenance = {
    kind: 'screenshot',
    provider: input.provider,
    observedAt,
    importedAt: at,
  };
  let s = start;
  for (const reading of input.readings) {
    const res = s.resources.find((item) => item.id === reading.resourceId && item.gameId === game.id && !item.deleted);
    const value = res ? clampInt(reading.value, res.cap) : undefined;
    if (!res || value == null) continue;
    let reserve = reading.reserve != null && res.reserveCap > 0 ? clampInt(reading.reserve, res.reserveCap) : undefined;
    // A reading of the main bar alone carries the projected reserve over, as setEnergy does.
    if (reserve == null && res.reserveCap > 0) {
      const snap = latestSnapshots(s.snapshots).get(res.id);
      const kept = snap ? (projectEnergy(res, snap, at, game).reserve ?? snap.reserve) : undefined;
      reserve = kept != null ? clampInt(kept, res.reserveCap) : undefined;
    }
    s = recordEnergySnapshot(
      s,
      { resourceId: res.id, value, ...(reserve != null ? { reserve } : {}), provenance },
      at,
      observedAt,
    );
  }
  for (const item of input.tasks) {
    const task = s.tasks.find((t) => t.id === item.taskId && t.gameId === game.id && !t.deleted);
    if (!task) continue;
    // An older screenshot ticks the period it was taken in, not the one open now.
    const periodKey = taskPeriodKey(game, task, observedAt);
    const target = effectiveCountTarget(task);
    const countDone = item.action === 'count' ? clampInt(item.countDone ?? NaN, target) : undefined;
    if (item.action === 'count' && countDone == null) continue;
    s = {
      ...s,
      completions: upsert(s.completions, {
        id: completionId(task.id, periodKey),
        taskId: task.id,
        periodKey,
        done: countDone == null ? true : countDone >= target,
        ...(countDone != null ? { countDone } : {}),
        updatedAt: at,
        provenance,
      }),
    };
  }
  const currency = input.savings?.currency != null ? clampInt(input.savings.currency, MAX_SAVINGS_AMOUNT) : undefined;
  const tickets = input.savings?.tickets != null ? clampInt(input.savings.tickets, MAX_SAVINGS_AMOUNT) : undefined;
  if (currency != null || tickets != null) {
    const current = game.savings;
    const savings = {
      ...(current ?? { participation: 1, goals: [] }),
      currency: currency ?? current?.currency ?? 0,
      tickets: tickets ?? current?.tickets ?? 0,
      takenAt: Math.max(1, observedAt),
    };
    s = { ...s, games: patchIn(s.games, game.id, { savings }) };
  }
  for (const item of input.events ?? []) {
    const event = s.events.find((ev) => ev.id === item.eventId && ev.gameId === game.id && !ev.deleted);
    if (event) s = { ...s, events: patchIn(s.events, event.id, eventProgressPatch(event, item.progress)) };
  }
  return s;
}

export function adjustEnergyGainState(s: AppState, resourceId: string, delta: number): AppState {
  const res = s.resources.find((r) => r.id === resourceId && !r.deleted);
  if (!res) return s;
  const game = s.games.find((g) => g.id === res.gameId);
  const snap = latestSnapshots(s.snapshots).get(resourceId);
  const at = now();
  const proj = projectEnergy(res, snap, at, game);
  const next = Math.max(0, Math.min(res.cap, proj.value + delta));
  // Persist the PROJECTED reserve, not the snapshot's — reserve keeps growing
  // while the bar is capped and a quick adjustment must not roll it back.
  const rawReserve = res.reserveCap > 0 ? (proj.reserve ?? snap?.reserve) : undefined;
  const clampedReserve = rawReserve != null ? Math.min(res.reserveCap, Math.max(0, Math.round(rawReserve))) : undefined;
  // Preserve fractional regeneration phase across +/- spends when below cap.
  let takenAtOverride: number | undefined;
  if (
    effectiveResourceKind(res) === 'regen' &&
    res.regenMinutes > 0 &&
    snap &&
    proj.value < res.cap &&
    next < res.cap
  ) {
    const frac = proj.precise - Math.floor(proj.precise);
    if (frac > 1e-6 && frac < 1 - 1e-6) {
      takenAtOverride = at - Math.round(frac * res.regenMinutes * 60_000);
    }
  }
  return recordEnergySnapshot(
    s,
    { resourceId, value: next, ...(clampedReserve != null ? { reserve: clampedReserve } : {}) },
    at,
    takenAtOverride,
  );
}
