import {
  applyAction,
  assertStateCapacity,
  eventRef,
  MAX_EVENT_FEED_BYTES,
  RemoteEventFeedSchema,
  sourceEventId,
  type AppState,
  type GameEvent,
  type RemoteEventImportResult,
} from '@memoria/shared';
import { planSeedImport, SEED_UPDATED, type PlannedSeed, type SeedBundle } from '../data/seed-events';
import { uid } from '../util';
import { now, patchSettings } from './helpers';

export type EventUpsert = Partial<GameEvent> & { gameId: string };

export function applyEventUpsert(byId: Map<string, GameEvent>, ev: EventUpsert): void {
  if (ev.id) {
    const existing = byId.get(ev.id);
    if (existing) {
      byId.set(ev.id, { ...existing, ...ev, updatedAt: now() });
      return;
    }
  }
  const t = now();
  const item: GameEvent = {
    id: ev.id ?? uid(),
    gameId: ev.gameId,
    name: ev.name ?? 'Event',
    type: ev.type ?? 'event',
    category: ev.category,
    bannerKind: ev.bannerKind,
    sort: ev.sort,
    start: ev.start ?? t,
    end: ev.end ?? t + 7 * 86_400_000,
    dailyTouch: ev.dailyTouch ?? false,
    notify: ev.notify ?? true,
    done: ev.done,
    notes: ev.notes ?? '',
    sourceKey: ev.sourceKey,
    // Only the bundled feed sets this. A hand-made event stays unstamped, which
    // is what keeps the refresh from ever considering it its own to rewrite.
    ...(ev.seedHash === undefined ? {} : { seedHash: ev.seedHash }),
    updatedAt: t,
  };
  byId.set(item.id, item);
}

export function liveEvent(state: AppState, id: string): GameEvent | undefined {
  return state.events.find((event) => event.id === id && !event.deleted);
}

/**
 * Saves an event's progress in one change: the row's `done` / `partsDone` for
 * older readers, and its `ev:` mark, which eventStatus treats as the authority
 * (Schema 14).
 */
export function writeEventProgress(
  state: AppState,
  eventId: string,
  patch: (event: GameEvent) => { parts?: number; partsDone: number; done: boolean },
): AppState {
  const event = liveEvent(state, eventId);
  if (!event) return state;
  const fields = patch(event);
  const byId = new Map(state.events.map((item) => [item.id, item]));
  applyEventUpsert(byId, { id: event.id, gameId: event.gameId, ...fields });
  const rowed = { ...state, events: [...byId.values()] };
  const mark = fields.done ? 'done' : fields.partsDone > 0 ? 'partial' : null;
  return applyAction(
    rowed,
    { kind: 'track.mark', gameId: event.gameId, ref: eventRef(event), state: mark },
    { via: 'ui', now: now(), makeId: uid },
  ).state;
}

export function applySeedPlan(state: AppState, plan: PlannedSeed[], version = SEED_UPDATED): AppState {
  const byId = new Map(state.events.map((event) => [event.id, event]));
  for (const item of plan) {
    // A row the bundle has withdrawn. Tombstoned rather than dropped, so the
    // withdrawal survives a merge instead of the row reappearing from a peer.
    if (item.kind === 'remove') {
      const existing = item.eventId ? byId.get(item.eventId) : undefined;
      if (existing) byId.set(existing.id, { ...existing, deleted: true, updatedAt: now() });
      continue;
    }
    // Baseline-only: record what the bundle believes without rewriting the row,
    // so an existing note or muted alert is not the price of getting stamped.
    if (item.kind === 'stamp') {
      const existing = item.eventId ? byId.get(item.eventId) : undefined;
      if (existing) byId.set(existing.id, { ...existing, seedHash: item.hash, updatedAt: now() });
      continue;
    }
    const seed = item.seed;
    if (!seed || item.start === undefined || item.end === undefined) continue;
    const existing = item.eventId ? byId.get(item.eventId) : undefined;
    if (existing && existing.seedHash === undefined) {
      // Legacy rows have no baseline. Correct only the historical importer fields;
      // notes and alert preferences may already belong to the user.
      applyEventUpsert(byId, {
        id: existing.id,
        gameId: item.gameId,
        name: seed.name,
        start: item.start,
        end: item.end,
        seedHash: item.hash,
      });
      continue;
    }
    applyEventUpsert(byId, {
      id: item.eventId ?? sourceEventId(item.gameId, seed.sourceKey),
      gameId: item.gameId,
      name: seed.name,
      type: seed.type,
      category: seed.category,
      bannerKind: seed.bannerKind,
      start: item.start,
      end: item.end,
      dailyTouch: seed.dailyTouch ?? false,
      reward: seed.reward,
      notify: seed.notify ?? true,
      notes: seed.notes ?? '',
      sourceKey: seed.sourceKey,
      // Records what the bundle wrote, so the next refresh can recognise an
      // untouched row and, just as importantly, recognise an edited one.
      seedHash: item.hash,
    });
  }
  const events = [...byId.values()];
  if (state.settings.seedImportedVersion === version) return { ...state, events };
  // Record the stamp so the refresh pass does not re-apply the bundled name and
  // dates over a user's edit on every subsequent load.
  return patchSettings({ ...state, events }, { seedImportedVersion: version }, now());
}

/**
 * Plan against the full document. The refresh stamp is global, so scoping this
 * to one new game could mark older accounts refreshed before they get fixes.
 */
export function seedBundledEvents(state: AppState, at: number, bundle?: SeedBundle): AppState {
  const plan = planSeedImport(state, at, undefined, bundle);
  return plan.length > 0 ? applySeedPlan(state, plan, bundle?.updated) : state;
}

export function importRemoteEventsAction(
  state: AppState,
  payload: unknown,
  batch: (fn: (s: AppState) => AppState, label?: string) => void,
): RemoteEventImportResult {
  let bytes = Infinity;
  try {
    bytes = new TextEncoder().encode(JSON.stringify(payload)).byteLength;
  } catch {
    /* Invalid input is rejected below. */
  }
  const parsed = bytes <= MAX_EVENT_FEED_BYTES ? RemoteEventFeedSchema.safeParse(payload) : null;
  if (!parsed?.success) return { applied: 0, skipped: true, error: 'Event update was invalid. Kept saved events.' };
  const feed = parsed.data;
  const at = now();
  const generatedAt = Date.parse(feed.generatedAt);
  const current = state.settings.remoteFeedVersion;
  if (generatedAt > at + 300_000 || feed.seedUpdated > new Date(at).toISOString().slice(0, 10))
    return { applied: 0, skipped: true, error: 'Event update has a future date.' };
  if (
    feed.seedUpdated < SEED_UPDATED ||
    (current && (generatedAt < Date.parse(current.generatedAt) || feed.seedUpdated < current.seedUpdated))
  )
    return { applied: 0, skipped: true };
  // Equal publication time with different contents is ambiguous. A reviewed
  // correction must carry a later publication timestamp.
  if (current && generatedAt === Date.parse(current.generatedAt) && feed.revision !== current.revision)
    return { applied: 0, skipped: true };
  const plan = planSeedImport(state, at, feed);
  if (!plan.length && current?.revision === feed.revision) return { applied: 0, skipped: true };
  batch((currentState) => {
    const next = applySeedPlan(currentState, plan, feed.seedUpdated);
    const result = patchSettings(
      next,
      {
        remoteFeedVersion: {
          generatedAt: feed.generatedAt,
          seedUpdated: feed.seedUpdated,
          revision: feed.revision,
          receivedAt: at,
        },
      },
      at,
    );
    assertStateCapacity(result);
    return result;
  }, 'Feed import');
  return { applied: plan.length, skipped: false };
}
