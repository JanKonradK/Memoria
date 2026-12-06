// The merge and validation the Windows app runs on its own data file.
//
// Bundled for QuickJS inside Memoria.exe (see desktop/tauri/src/core.rs), so
// the PC merges phone and window edits with exactly the code the app runs.
// Rust does the file reads and writes; everything about the document's shape
// stays here.
import {
  ACTION_SPECS,
  AppActionSchema,
  applyAction,
  assertSyncProtocol,
  boundHistory,
  checkpoint,
  compactState,
  emptyHistory,
  jsonBytes,
  localDayKey,
  recordAction,
  buildNotificationPlan,
  mergeState,
  normalizeState,
  MAX_SYNC_BYTES,
  safeParseAppState,
  stampChanges,
  TOMBSTONE_RETENTION_MS,
  VIAS,
} from '@memoria/shared';

const parse = (raw) => (raw == null ? null : JSON.parse(raw));

/** The document without the PC's local history, which older versions kept inside it. */
function withoutHistory(disk) {
  if (!disk || typeof disk !== 'object' || !('localHistory' in disk)) return disk;
  const { localHistory: ignored, ...state } = disk;
  void ignored;
  return state;
}

/** A saved history, or null when it is missing or not a history. */
function readHistory(value) {
  return value && typeof value === 'object' && Array.isArray(value.journal) && Array.isArray(value.checkpoints)
    ? value
    : null;
}

/** history.json, or null when it is missing or damaged. Local history never blocks a sync. */
function parseHistory(raw) {
  try {
    return readHistory(parse(raw));
  } catch {
    return null;
  }
}

/**
 * state.json and history.json as the merge and apply paths both start from:
 * history moved out of a legacy state.json, and a migration recorded.
 * `changed` and `historyChanged` say a file needs writing even if nothing else happens.
 */
function openDocument(rawState, rawHistory, now) {
  const raw = parse(rawState);
  // Older versions kept up to 16 MB of history inside state.json; cut it to today's limits.
  const legacyHistory = raw && typeof raw === 'object' ? readHistory(raw.localHistory) : null;
  // Moving history out of state.json rewrites it even when nothing else changed.
  let changed = Boolean(raw && typeof raw === 'object' && 'localHistory' in raw);
  const disk = withoutHistory(raw);
  const current = normalizeState(disk);
  const savedHistory = parseHistory(rawHistory);
  let localHistory = savedHistory ?? (legacyHistory && boundHistory(legacyHistory)) ?? emptyHistory('PC core');
  let historyChanged = savedHistory == null && legacyHistory != null;
  if (disk && disk.schemaVersion !== current.schemaVersion) {
    localHistory = checkpoint(localHistory, disk, 'Before migration', now, `migration-${now}`);
    localHistory = recordAction(localHistory, disk, current, 'Migration', now, `migration-${now}`);
    changed = true;
    historyChanged = true;
  }
  return { current, localHistory, changed, historyChanged };
}

/** The first write of a local day keeps a copy of the state as it was. */
function withDailyCheckpoint({ current, localHistory, historyChanged }, tz, now) {
  const day = localDayKey(now, tz);
  if (localHistory.checkpoints.some((item) => item.label === 'Daily checkpoint' && localDayKey(item.at, tz) === day))
    return { localHistory, historyChanged };
  return {
    localHistory: checkpoint(localHistory, current, 'Daily checkpoint', now, `daily-${day}`),
    historyChanged: true,
  };
}

/** The saved document, normalized, as JSON. `raw` is null when there is no file yet. */
export function read(raw) {
  return JSON.stringify(normalizeState(withoutHistory(parse(raw))));
}

/** The same device plan as Android, evaluated against the current PC data file. */
export function notificationPlan(raw, now) {
  return JSON.stringify(buildNotificationPlan(normalizeState(withoutHistory(parse(raw))), now));
}

/**
 * Merges an incoming document into the saved one.
 *
 * `rawState` is state.json, `rawHistory` is history.json (null when there is
 * none yet). A state.json written by an older version may still carry its
 * history inside; that is moved out here, and the returned state never has it.
 *
 * Returns `{ status, stateJson, historyJson, changed, historyChanged, json }`
 * (`json` is `stateJson`, kept for older callers) or `{ status, error }`.
 */
export function merge(rawState, rawHistory, incomingJson) {
  // The two-argument form of earlier builds: (rawState, incomingJson).
  if (incomingJson === undefined) {
    incomingJson = rawHistory;
    rawHistory = null;
  }
  let incoming;
  try {
    incoming = JSON.parse(incomingJson);
  } catch {
    return { status: 400, error: 'Request body is not valid JSON.' };
  }
  const state = incoming?.state;
  try {
    assertSyncProtocol(state);
  } catch (error) {
    return { status: 426, error: error.message };
  }
  const parsed = safeParseAppState(state);
  if (!parsed.success) return { status: 400, error: `Invalid app state: ${parsed.error}` };
  const now = Date.now();
  const opened = openDocument(rawState, rawHistory, now);
  const { current } = opened;
  let combined;
  try {
    // Normalizing the incoming copy first drops impossible future readings
    // before they can replace the current PC reading.
    combined = mergeState(current, normalizeState(state));
  } catch (error) {
    if (error?.name === 'StateCapacityError') return { status: 413, error: error.message };
    throw error;
  }
  // Tombstones older than the retention window have reached every device;
  // the phone drops them too, so the PC file does not keep growing.
  combined = compactState(combined, now - TOMBSTONE_RETENTION_MS);
  const merged = safeParseAppState(combined);
  if (!merged.success) return { status: 500, error: 'The merged state failed validation. No data was changed.' };
  const stateJson = JSON.stringify(merged.data);
  const arrived = stateJson !== JSON.stringify(current);
  const changed = opened.changed || arrived;
  let { localHistory, historyChanged } = withDailyCheckpoint(opened, merged.data.settings.localTz, now);
  if (arrived) {
    const before = localHistory;
    localHistory = recordAction(
      localHistory,
      current,
      merged.data,
      'Sync arrivals',
      now,
      `sync-${now}-${localHistory.journal.length}`,
    );
    if (localHistory !== before) historyChanged = true;
  }
  const historyJson = JSON.stringify(localHistory);
  return { status: 200, stateJson, historyJson, changed, historyChanged, json: stateJson };
}

/**
 * Applies shared actions (shared/src/actions.ts) to the saved document: the
 * tray, the quick card and a replayed phone queue change the PC file through
 * the same handlers the app runs.
 *
 * `actionsJson` is `{ actions, via?, provider?, now? }` or a bare array of
 * actions. Every action is validated before any is applied; one bad action
 * rejects the whole batch. Returns `{ status, stateJson, historyJson, changed,
 * historyChanged, changedCollections, undoActions, summaryJson }` or `{ status, error }`.
 * `summaryJson` repeats `{ changed, changedCollections, undoActions }` as JSON for Rust.
 */
export function apply(rawState, rawHistory, actionsJson) {
  let body;
  try {
    body = JSON.parse(actionsJson);
  } catch {
    return { status: 400, error: 'Request body is not valid JSON.' };
  }
  const request = Array.isArray(body) ? { actions: body } : body;
  if (!request || !Array.isArray(request.actions)) return { status: 400, error: 'Send a list of actions.' };
  const via = request.via ?? 'action';
  if (!VIAS.includes(via)) return { status: 400, error: `Unknown action source: ${String(via)}.` };
  const actions = [];
  for (const raw of request.actions) {
    const parsed = AppActionSchema.safeParse(raw);
    if (!parsed.success)
      return { status: 400, error: `Invalid action: ${parsed.error.issues[0]?.message ?? 'unknown'}` };
    actions.push(parsed.data);
  }
  const now = Number.isFinite(request.now) ? request.now : Date.now();
  const opened = openDocument(rawState, rawHistory, now);
  const { current } = opened;
  let ids = 0;
  const context = {
    via,
    now,
    ...(typeof request.provider === 'string' ? { provider: request.provider.slice(0, 60) } : {}),
    makeId: () => `pc-${now.toString(36)}-${(ids++).toString(36)}`,
  };
  let next = current;
  const changedCollections = new Set();
  const undoActions = [];
  for (const action of actions) {
    const result = applyAction(next, action, context);
    next = result.state;
    for (const name of result.changedCollections) changedCollections.add(name);
    if (result.undoAction) undoActions.unshift(result.undoAction);
  }
  if (!changedCollections.size && !opened.changed) {
    const stateJson = JSON.stringify(current);
    return applied(stateJson, JSON.stringify(opened.localHistory), false, opened.historyChanged, [], []);
  }
  let { localHistory, historyChanged } = withDailyCheckpoint(opened, current.settings.localTz, now);
  const stamped = stampChanges(current, next, localHistory, now);
  const compacted = compactState(stamped.state, now - TOMBSTONE_RETENTION_MS);
  const checked = safeParseAppState(compacted);
  if (!checked.success)
    return { status: 400, error: `The change failed validation. No data was changed: ${checked.error}` };
  const stateJson = JSON.stringify(checked.data);
  if (jsonBytes(checked.data) > MAX_SYNC_BYTES)
    return { status: 413, error: 'The change would exceed the 8 MB sync limit. No data was changed.' };
  const label = actions.length === 1 ? (ACTION_SPECS[actions[0].kind]?.label ?? 'Action') : `${actions.length} actions`;
  const recorded = recordAction(
    { ...localHistory, clock: stamped.clock },
    current,
    checked.data,
    label,
    now,
    `apply-${now}-${localHistory.journal.length}`,
  );
  if (recorded !== localHistory) historyChanged = true;
  localHistory = recorded;
  return applied(stateJson, JSON.stringify(localHistory), true, historyChanged, [...changedCollections], undoActions);
}

function applied(stateJson, historyJson, changed, historyChanged, changedCollections, undoActions) {
  const summary = { changed, changedCollections, undoActions };
  return { status: 200, stateJson, historyJson, historyChanged, ...summary, summaryJson: JSON.stringify(summary) };
}
