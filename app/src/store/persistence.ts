import {
  adoptGameNotes,
  assertStateCapacity,
  assertSyncProtocol,
  boundHistory,
  checkpoint,
  collapseSourceTwins,
  compactState,
  COMPLETION_RETENTION_MS,
  emptyHistory,
  emptyState,
  localDayKey,
  mergeState,
  normalizeState,
  presetForGame,
  pruneCompletions,
  recordAction,
  safeParseAppState,
  seedMissingRegenSnapshots,
  stampChanges,
  thinStateSnapshots,
  TOMBSTONE_RETENTION_MS,
  type AppState,
  type LocalHistory,
  type QuickChip,
} from '@memoria/shared';
import {
  del as idbDel,
  delMany as idbDelMany,
  get as idbGet,
  getMany as idbGetMany,
  set as idbSet,
  setMany as idbSetMany,
} from 'idb-keyval';
import { planSeedImport, pruneRetiredSeedEvents, SEED_RETENTION_MS } from '../data/seed-events';
import { launcherFetch, servedByLauncher } from '../launcher';
import { assembleSlices, dirtySlices, SLICE_KEYS, SLICE_META_KEY } from '../state-slices';
import { uid } from '../util';
import { applySeedPlan } from './events';
import { now, sameJson } from './helpers';

/**
 * The whole document under one key: what builds before the sliced layout
 * (state-slices.ts) wrote, and where an adopted or PC-served document lands
 * before its first sliced write retires it.
 */
const IDB_KEY = 'memoria-state';
const IDB_HISTORY_KEY = 'memoria-history';

type LegacyStoredDocument = AppState & { localHistory?: LocalHistory };
type StoredRead = { raw: unknown; layout: 'sliced' | 'single' };

export interface PersistenceStoreHandle {
  getState(): {
    state: AppState;
    history: LocalHistory;
    loaded: boolean;
    saveError: string;
    load(): Promise<void>;
    replaceState(next: AppState): void;
    batch(fn: (s: AppState) => AppState, label?: string): void;
  };
  setState(
    partial: Partial<{
      state: AppState;
      history: LocalHistory;
      loaded: boolean;
      loadError: string;
      saveError: string;
    }>,
  ): void;
}

let storeHandle: PersistenceStoreHandle | null = null;

export function bindPersistenceStore(handle: PersistenceStoreHandle): void {
  storeHandle = handle;
}

let persistTimer: ReturnType<typeof setTimeout> | undefined;
let pendingState: AppState | null = null;
let pendingHistory: LocalHistory | null = null;
let pendingBroadcast = false;
let lastWrittenState: AppState | null = null;
let lastWrittenHistory: LocalHistory | null = null;
let persistInFlight: Promise<void> | null = null;
let storageEpoch = 0;
let storedReadInFlight: { epoch: number; promise: Promise<StoredRead | undefined> } | null = null;
let migrationWriteInFlight: Promise<void> | null = null;
let clearInFlight: Promise<void> | null = null;
/** The loaded document came from the single key: the next full sliced write retires it. */
let retireSingleKey = false;
const TAB_ID = uid();
let tabChannel: BroadcastChannel | null = null;
let purgeScheduled = false;

function withIdbLock<T>(fn: () => Promise<T>): Promise<T> {
  if (typeof navigator !== 'undefined' && navigator.locks && typeof navigator.locks.request === 'function') {
    return navigator.locks.request('memoria-idb-write', () => fn());
  }
  return fn();
}

function ensureTabChannel(): void {
  if (tabChannel || servedByLauncher() || typeof BroadcastChannel === 'undefined') return;
  const channel = new BroadcastChannel('memoria-state');
  channel.addEventListener('message', (event: MessageEvent<{ type?: unknown; sender?: unknown }>) => {
    const data = event.data;
    if (!data || typeof data !== 'object' || data.sender === TAB_ID || !storeHandle) return;
    if (data.type === 'cleared') {
      void storeHandle.getState().load();
      return;
    }
    if (data.type === 'saved') {
      const epoch = storageEpoch;
      void readCurrentDocument()
        .then((latest) => {
          if (epoch !== storageEpoch || !latest || !storeHandle) return;
          const parsed = safeParseAppState(latest.raw);
          if (!parsed.success) return;
          storeHandle.getState().replaceState(mergeState(storeHandle.getState().state, normalizeState(parsed.data)));
        })
        .catch(() => undefined);
    }
  });
  tabChannel = channel;
}

function notifyOtherTabs(type: 'saved' | 'cleared'): void {
  if (servedByLauncher()) return;
  ensureTabChannel();
  try {
    tabChannel?.postMessage({ type, sender: TAB_ID });
  } catch {
    tabChannel = null;
  }
}

export function closeTabSyncForTest(): void {
  try {
    tabChannel?.close();
  } catch {
    // Ignore already-closed test channels.
  }
  tabChannel = null;
}

export function ensureDailyCheckpoint(
  history: LocalHistory,
  state: AppState,
  at: number,
): { history: LocalHistory; added: boolean } {
  const day = localDayKey(at, state.settings.localTz);
  if (
    history.checkpoints.some(
      (item) => item.label === 'Daily checkpoint' && localDayKey(item.at, state.settings.localTz) === day,
    )
  ) {
    return { history, added: false };
  }
  return { history: checkpoint(history, state, 'Daily checkpoint', at, uid()), added: true };
}

export function persist(
  state: AppState,
  history: LocalHistory = storeHandle!.getState().history,
  options: { broadcast?: boolean } = {},
): void {
  clearTimeout(persistTimer);
  pendingState = state;
  pendingHistory = history;
  if (options.broadcast) pendingBroadcast = true;
  persistTimer = setTimeout(() => {
    void flushPersist().catch(() => undefined);
  }, 120);
}

/**
 * Flush the pending IndexedDB write on lifecycle boundaries. IndexedDB has no
 * synchronous API, so an instant process kill still leaves a small residual loss window.
 */
export async function flushPersist(): Promise<void> {
  clearTimeout(persistTimer);
  persistTimer = undefined;
  if (persistInFlight) {
    await persistInFlight;
    return flushPersist();
  }
  const state = pendingState;
  const history = pendingHistory;
  const broadcast = pendingBroadcast;
  if (!state && !history) return;
  pendingState = null;
  pendingHistory = null;
  pendingBroadcast = false;
  // This is the last boundary shared by every local writer. Keeping the guard
  // here preserves debounce performance while making an invalid disk write
  // impossible even if a future mutation forgets its own range check.
  persistInFlight = (async () => {
    let wroteState = false;
    try {
      await withIdbLock(async () => {
        if (state && state !== lastWrittenState) {
          // A reading log over the limit is thinned on its way to disk. Any
          // other collection over capacity still refuses the write. Every path
          // into memory (load, import, sync, restore) has already normalized,
          // so an edit writes only the collections it changed, in one
          // transaction.
          const fitted = thinStateSnapshots(state);
          assertStateCapacity(fitted);
          const full = lastWrittenState === null;
          const entries = dirtySlices(fitted, lastWrittenState);
          if (entries.length) await idbSetMany(entries);
          // The single-key copy goes only once the sliced copy is known to be there.
          if (full && retireSingleKey && (await idbGet(SLICE_META_KEY)) !== undefined) {
            await idbDel(IDB_KEY);
            retireSingleKey = false;
          }
          lastWrittenState = fitted;
          wroteState = true;
        }
        if (history && history !== lastWrittenHistory) {
          await idbSet(IDB_HISTORY_KEY, history);
          lastWrittenHistory = history;
        }
      });
      if (storeHandle?.getState().saveError) storeHandle.setState({ saveError: '' });
      if (broadcast && wroteState) notifyOtherTabs('saved');
    } catch (error) {
      // A newer edit takes priority. Otherwise retain unfinished writes for retry.
      if (!wroteState && state) pendingState ??= state;
      if (history && history !== lastWrittenHistory) pendingHistory ??= history;
      pendingBroadcast ||= broadcast;
      storeHandle?.setState({
        saveError: error instanceof Error ? error.message : 'The device could not save your changes.',
      });
      throw error;
    }
  })();
  try {
    await persistInFlight;
  } finally {
    persistInFlight = null;
  }
  if (pendingState || pendingHistory) await flushPersist();
}

/**
 * Whether anything legacy-import.ts repairs is present: a preset game with no
 * preset key, or Genshin's retired badge or palette. Checked here so that
 * module loads only when there is work for it.
 */
export function needsLegacyRepair(state: AppState): boolean {
  return state.games.some((game) => {
    const preset = presetForGame(game);
    if (!preset) return false;
    if (!game.deleted && !game.presetKey) return true;
    return preset.key === 'genshin' && (game.short.toLowerCase() === 'gi' || game.color.toLowerCase() === '#fefef3');
  });
}

/** Applies the legacy repairs when there are any, loading their module only then. */
async function repairLegacy(state: AppState): Promise<{ state: AppState; repaired: boolean }> {
  if (!needsLegacyRepair(state)) return { state, repaired: false };
  const { migrateGenshinBadge, migrateLegacyIdentity } = await import('../legacy-import');
  const badge = migrateGenshinBadge(state, now());
  const identity = migrateLegacyIdentity(badge.state, now());
  return { state: identity.state, repaired: badge.repaired || identity.repaired };
}

/**
 * Quick spends arrived in the presets after many games were added. A game with
 * no quick-spend rows at all, not even deleted ones, gets its preset's. The ids
 * are fixed, so two devices doing this before they sync still agree.
 */
function seedPresetChips(state: AppState): AppState {
  const added: QuickChip[] = [];
  for (const game of state.games) {
    if (game.deleted || state.chips.some((chip) => chip.gameId === game.id)) continue;
    const chips = presetForGame(game)?.chips ?? [];
    chips.forEach((chip, sort) =>
      added.push({ ...chip, id: `preset-chip:${game.id}:${sort}`, gameId: game.id, sort, updatedAt: 1 }),
    );
  }
  return added.length ? { ...state, chips: [...state.chips, ...added] } : state;
}

async function stateForStorage(raw: unknown): Promise<{ state: AppState; repaired: boolean }> {
  const normalized = seedMissingRegenSnapshots(normalizeState(raw), now(), uid);
  const pruned = pruneCompletions(normalized, now() - COMPLETION_RETENTION_MS);
  const swept = pruneRetiredSeedEvents(pruned, now() - SEED_RETENTION_MS);
  const legacy = await repairLegacy(swept);
  const state = seedPresetChips(collapseSourceTwins(legacy.state, now()));
  const parsed = safeParseAppState(raw);
  // Successful transforms matter too: future clocks and inferred legacy fields
  // are safe in memory only after repair, so leave no poisoned original on disk.
  const schemaChanged =
    raw !== undefined && (!parsed.success || !sameJson(parsed.data, raw) || !sameJson(parsed.data, normalized));
  return {
    state,
    repaired:
      schemaChanged ||
      legacy.repaired ||
      state !== legacy.state ||
      state.completions.length !== normalized.completions.length ||
      // A sweep that is not written back runs again on every single load.
      state.events.length !== normalized.events.length,
  };
}

/** The current document: the sliced copy when there is one, else the single key. */
async function readCurrentDocument(): Promise<StoredRead | undefined> {
  const sliced = assembleSlices(await idbGetMany([...SLICE_KEYS]));
  if (sliced) return { raw: sliced, layout: 'sliced' };
  const single = await idbGet(IDB_KEY);
  return single !== undefined ? { raw: single, layout: 'single' } : undefined;
}

async function readStoredState(epoch: number): Promise<StoredRead | undefined> {
  // StrictMode and Refresh can overlap. Share adoption work within one storage
  // lifetime, while allowing a new lifetime to ignore a stale pending read.
  if (storedReadInFlight?.epoch === epoch) return storedReadInFlight.promise;
  const promise = readAndAdoptStoredState(epoch);
  storedReadInFlight = { epoch, promise };
  try {
    return await promise;
  } finally {
    if (storedReadInFlight?.promise === promise) storedReadInFlight = null;
  }
}

async function writeAdoptedSingleKey(value: unknown): Promise<void> {
  const write = idbSet(IDB_KEY, value);
  migrationWriteInFlight = write;
  try {
    await write;
  } finally {
    if (migrationWriteInFlight === write) migrationWriteInFlight = null;
  }
}

async function readAndAdoptStoredState(epoch: number): Promise<StoredRead | undefined> {
  const existing = await readCurrentDocument();
  if (epoch !== storageEpoch) return undefined;
  if (existing !== undefined) return existing;

  // Only a device with no current document reads the names before the last rename.
  const { legacyCandidates } = await import('../legacy-import');
  const candidates = await legacyCandidates();
  if (epoch !== storageEpoch) return undefined;
  for (const candidate of candidates) {
    // Re-check immediately before writing so an already-created value wins.
    const current = await readCurrentDocument();
    if (epoch !== storageEpoch) return undefined;
    if (current !== undefined) return current;

    await writeAdoptedSingleKey(candidate.value);
    if (epoch !== storageEpoch) return undefined;
    const migrated = await idbGet(IDB_KEY);
    if (epoch !== storageEpoch) return undefined;
    if (migrated === undefined) continue;

    // Only the key that was actually adopted is cleared. Any other identity's
    // document stays exactly where it is: it is not what this build loads, but
    // deleting someone's only copy of data we chose not to adopt is worse than
    // leaving a stale key behind.
    try {
      await idbDel(candidate.key);
    } catch {
      // The new copy is durable; leaving the old one makes a later retry safe.
    }
    return { raw: migrated, layout: 'single' };
  }
  if (servedByLauncher()) {
    // A new desktop profile must read the existing PC document before its first
    // sync write. Merging fresh defaults first can replace zero-clock settings.
    // A failed read stays on the recovery screen instead of posting an empty app.
    const response = await launcherFetch('/api/state', { signal: AbortSignal.timeout(30_000) });
    if (!response.ok) throw new Error(`The PC data could not be opened (HTTP ${response.status}).`);
    const body = (await response.json()) as { state?: unknown } | null;
    assertSyncProtocol(body?.state);
    const parsed = safeParseAppState(body?.state);
    if (!parsed.success) throw new Error('The PC data is invalid. Update Memoria and try again.');
    if (epoch !== storageEpoch) return undefined;
    // Clear or another writer may have filled the key during the request.
    const current = await readCurrentDocument();
    if (epoch !== storageEpoch) return undefined;
    if (current !== undefined) return current;
    await writeAdoptedSingleKey(parsed.data);
    if (epoch !== storageEpoch) return undefined;
    return { raw: parsed.data, layout: 'single' };
  }
  return undefined;
}

/**
 * Plaintext credentials from retired notification channels (legacy-import.ts)
 * are purged once per session, while the app idles, so startup never waits on it.
 */
function schedulePurgeRetiredSecrets(): void {
  if (purgeScheduled) return;
  purgeScheduled = true;
  const run = () =>
    void import('../legacy-import')
      .then((legacy) => legacy.purgeRetiredSecrets())
      .catch(() => (purgeScheduled = false));
  if (typeof requestIdleCallback === 'function') requestIdleCallback(run, { timeout: 5000 });
  else setTimeout(run, 0);
}

export function announceMutation(): void {
  document.dispatchEvent(new CustomEvent('tg-mutated'));
}

export async function loadStoredDocument(handle: PersistenceStoreHandle): Promise<void> {
  // A refresh started during Clear must read the result of Clear, not adopt
  // a legacy key while the deletion is still working through those keys.
  if (clearInFlight) await clearInFlight;
  const epoch = storageEpoch;
  handle.setState({ loadError: '' });
  schedulePurgeRetiredSecrets();
  const before = handle.getState().state;
  // Refresh must not replace an edit made during the debounce window.
  try {
    await flushPersist();
  } catch {
    // Keep the current view available so the user can retry or export it.
    if (handle.getState().loaded) return;
  }
  if (epoch !== storageEpoch) return;
  try {
    ensureTabChannel();
    const [read, storedHistory] = await Promise.all([readStoredState(epoch), idbGet<LocalHistory>(IDB_HISTORY_KEY)]);
    const disk = read?.raw;
    const legacyHistory = (disk as LegacyStoredDocument | undefined)?.localHistory;
    const raw =
      disk && typeof disk === 'object'
        ? Object.fromEntries(Object.entries(disk).filter(([key]) => key !== 'localHistory'))
        : disk;
    const stored = await stateForStorage(raw);
    if (epoch !== storageEpoch) return;
    const at = now();
    const editedWhileLoading = handle.getState().loaded && handle.getState().state !== before;
    const boundedStoredHistory = storedHistory ? boundHistory(storedHistory) : undefined;
    let history = editedWhileLoading
      ? handle.getState().history
      : boundedStoredHistory
        ? boundedStoredHistory
        : legacyHistory
          ? boundHistory(legacyHistory)
          : emptyHistory(uid());
    let next = editedWhileLoading
      ? collapseSourceTwins(mergeState(stored.state, handle.getState().state), at)
      : stored.state;
    if (stored.repaired && raw) {
      // Keep the original pre-migration document for recovery, including removed fields.
      const original = { ...(raw as LegacyStoredDocument) };
      delete original.localHistory;
      history = checkpoint(history, original as AppState, 'Before migration', at, uid());
      const baseline = normalizeState(raw);
      const stamped = stampChanges(baseline, next, history, at);
      next = stamped.state;
      history = recordAction({ ...history, clock: stamped.clock }, raw as AppState, next, 'Migration', at, uid());
    }
    // The same object when nothing was dropped, slimmed, or pruned, so a
    // slimmed tombstone is written once and not again on every load.
    const compacted = compactState(next, at - TOMBSTONE_RETENTION_MS);
    const compactedSomething = compacted !== next;
    next = compacted;
    const daily = ensureDailyCheckpoint(history, next, at);
    history = daily.history;
    const stateUnchangedOnDisk =
      raw !== undefined &&
      read?.layout === 'sliced' &&
      !editedWhileLoading &&
      !stored.repaired &&
      legacyHistory === undefined &&
      !compactedSomething;
    const historyUnchangedOnDisk =
      raw !== undefined &&
      !editedWhileLoading &&
      !stored.repaired &&
      legacyHistory === undefined &&
      storedHistory !== undefined &&
      history === storedHistory;
    retireSingleKey = read?.layout === 'single';
    lastWrittenState = stateUnchangedOnDisk ? next : null;
    lastWrittenHistory = historyUnchangedOnDisk ? history : null;
    handle.setState({ state: next, history, loaded: true, loadError: '' });
    if (raw !== undefined || editedWhileLoading || legacyHistory !== undefined || storedHistory !== undefined) {
      persist(next, history, { broadcast: false });
    }
    // Each game's old single notes box becomes a note of its own (notes.ts).
    if (handle.getState().state.games.some((game) => game.notes)) {
      handle.getState().batch((state) => adoptGameNotes(state, now()), 'Notes');
    }
    const seedPlan = planSeedImport(handle.getState().state, now());
    if (seedPlan.length > 0) handle.getState().batch((state) => applySeedPlan(state, seedPlan), 'Feed import');
  } catch (error) {
    if (epoch !== storageEpoch) return;
    handle.setState({
      loaded: false,
      loadError: error instanceof Error ? error.message : 'Local data could not be opened.',
    });
  }
}

function resetPendingWrites(): void {
  pendingState = null;
  pendingHistory = null;
  pendingBroadcast = false;
  lastWrittenState = null;
  lastWrittenHistory = null;
}

export async function clearStoredData(handle: PersistenceStoreHandle): Promise<void> {
  if (clearInFlight) return clearInFlight;
  ++storageEpoch;
  clearTimeout(persistTimer);
  persistTimer = undefined;
  resetPendingWrites();
  retireSingleKey = false;
  const clearing = (async () => {
    try {
      // Finish an older write before deleting, so it cannot restore cleared data.
      await persistInFlight?.catch(() => undefined);
      // An adoption write may have already started before this epoch changed.
      // Wait only for that write; stale reads can finish later and are ignored.
      await migrationWriteInFlight?.catch(() => undefined);
      resetPendingWrites();
      await idbDelMany([...SLICE_KEYS]);
      await idbDel(IDB_KEY);
      await idbDel(IDB_HISTORY_KEY);
      const { legacyCandidates, purgeRetiredSecrets } = await import('../legacy-import');
      // Every legacy document, INCLUDING the identity-suffixed ones the reader
      // deliberately leaves in place. Adoption is conservative because it must
      // not destroy data; an explicit wipe is the opposite, and leaving another
      // identity's copy behind here would make "clear local data" a lie.
      for (const { key } of await legacyCandidates()) await idbDel(key);
      // The same applies to the retired notification credentials, or the one
      // action a user takes to wipe the device leaves their bot token behind.
      purgeRetiredSecrets();
      try {
        // Left by the retired readings import and Calendar changes review.
        localStorage.removeItem('memoria-import-history');
        localStorage.removeItem('memoria-calendar-changes');
      } catch {
        // Restricted localStorage must not prevent clearing the main database.
      }
      handle.setState({
        state: emptyState(),
        history: emptyHistory(uid()),
        loaded: true,
        loadError: '',
        saveError: '',
      });
      notifyOtherTabs('cleared');
    } catch (error) {
      handle.setState({ loadError: error instanceof Error ? error.message : 'Local data could not be cleared.' });
    }
  })();
  clearInFlight = clearing;
  try {
    await clearing;
  } finally {
    if (clearInFlight === clearing) clearInFlight = null;
  }
}

if (typeof window !== 'undefined' && typeof document !== 'undefined') {
  window.addEventListener('pagehide', () => {
    void flushPersist().catch(() => undefined);
  });
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) void flushPersist().catch(() => undefined);
  });
}
