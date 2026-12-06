import { SETTINGS_FIELDS, type AppState, type Hlc } from './types';
import { RECORD_COLLECTIONS, compareHlc, legacyHlc, recordHlc, stateClocks, tickHlc } from './hlc';

type Collection = (typeof RECORD_COLLECTIONS)[number] | 'settings';
type Row = Record<string, unknown>;
export interface RecordChange {
  collection: Collection;
  id: string;
  before?: Row;
  after?: Row;
}
export interface JournalEntry {
  id: string;
  at: number;
  label: string;
  changes: RecordChange[];
  undone?: boolean;
}
export interface Checkpoint {
  id: string;
  at: number;
  label: string;
  state: AppState;
}
/**
 * Device-local only; never export it. The phone persists it beside state in the
 * same write; the PC keeps it in its own history.json so state.json stays small.
 */
export interface LocalHistory {
  deviceId: string;
  clock?: Hlc;
  journal: JournalEntry[];
  checkpoints: Checkpoint[];
}
export function emptyHistory(deviceId: string): LocalHistory {
  return { deviceId, journal: [], checkpoints: [] };
}
const META = new Set(['hlc', 'deviceId', 'updatedAt', 'fieldHlc', 'fieldUpdatedAt']);
function canonical(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(canonical);
  if (value && typeof value === 'object')
    return Object.fromEntries(
      Object.entries(value)
        .filter(([, item]) => item !== undefined)
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([key, item]) => [key, canonical(item)]),
    );
  return value;
}
export const sameValue = (a: unknown, b: unknown): boolean =>
  JSON.stringify(canonical(a)) === JSON.stringify(canonical(b));
function body(row?: Row): Row | undefined {
  return row && Object.fromEntries(Object.entries(row).filter(([key]) => !META.has(key)));
}
function rows(state: AppState, key: Collection): Row[] {
  return (
    (key === 'settings' ? [state.settings ?? {}] : Array.isArray(state[key]) ? state[key] : []) as unknown[]
  ).filter((row): row is Row => !!row && typeof row === 'object');
}
function rowId(row: Row): string {
  return typeof row.id === 'string' ? row.id : 'settings';
}
function put(state: AppState, key: Collection, list: Row[]): void {
  (state as unknown as Row)[key] = key === 'settings' ? list[0] : list;
}
/** A ledger row's entries, tolerating any shape. */
function entriesOf(row?: Row): Entries {
  const e = row?.e;
  return (e && typeof e === 'object' ? e : {}) as Entries;
}
/**
 * A ledger change as the journal keeps it: only the entries that changed, plus
 * the row's identity, so one tick on a 10,000-entry ledger costs a few dozen
 * bytes of history instead of the whole map twice.
 */
function compactLedgerChange(id: string, a?: Row, b?: Row): RecordChange {
  const left = entriesOf(a);
  const right = entriesOf(b);
  const keys = [...new Set([...Object.keys(left), ...Object.keys(right)])]
    .filter((key) => !sameValue(left[key], right[key]))
    .sort();
  const slim = (row: Row | undefined, entries: Entries): Row | undefined => {
    if (!row) return undefined;
    const kept = Object.fromEntries(keys.filter((key) => key in entries).map((key) => [key, entries[key]]));
    return {
      id: row.id,
      gameId: row.gameId,
      ...(row.deviceId !== undefined ? { deviceId: row.deviceId } : {}),
      ...(row.deleted !== undefined ? { deleted: row.deleted } : {}),
      e: kept,
    };
  };
  return {
    collection: 'achievementLedgers',
    id,
    ...(a ? { before: slim(a, left) } : {}),
    ...(b ? { after: slim(b, right) } : {}),
  };
}
export function diffState(before: AppState, after: AppState): RecordChange[] {
  const changes: RecordChange[] = [];
  for (const collection of [...RECORD_COLLECTIONS, 'settings'] as Collection[]) {
    const left = new Map(rows(before, collection).map((row) => [rowId(row), row]));
    const right = new Map(rows(after, collection).map((row) => [rowId(row), row]));
    for (const id of new Set([...left.keys(), ...right.keys()])) {
      const a = left.get(id),
        b = right.get(id);
      if (sameValue(a, b)) continue;
      changes.push(
        collection === 'achievementLedgers'
          ? compactLedgerChange(id, a, b)
          : { collection, id, ...(a ? { before: a } : {}), ...(b ? { after: b } : {}) },
      );
    }
  }
  return changes;
}
/** Stamp all changed rows once per action, after observing every received clock. */
export function stampChanges(
  before: AppState,
  candidate: AppState,
  history: LocalHistory,
  at: number,
): { state: AppState; clock: Hlc } {
  const observed = [
    ...stateClocks(before),
    ...stateClocks(candidate),
    ...(history.clock ? [history.clock] : []),
  ].reduce((a, b) => (compareHlc(a, b) >= 0 ? a : b), legacyHlc());
  const clock = tickHlc(history.deviceId, at, observed);
  const state = { ...candidate };
  for (const collection of [...RECORD_COLLECTIONS, 'settings'] as Collection[]) {
    const previous = new Map(rows(before, collection).map((row) => [rowId(row), row]));
    const candidateRows = rows(candidate, collection);
    const stampedRows = candidateRows.map((row) => {
      const old = previous.get(rowId(row));
      if (sameValue(body(old), body(row))) return old ?? row;
      const result = { ...row, hlc: clock, deviceId: history.deviceId, updatedAt: at };
      if (collection === 'achievementLedgers') Object.assign(result, { e: stampEntries(old?.e, row.e, clock) });
      if (collection === 'settings') {
        const fieldHlc = { ...before.settings.fieldHlc };
        for (const field of SETTINGS_FIELDS) {
          fieldHlc[field] = sameValue(old?.[field], row[field])
            ? (before.settings.fieldHlc?.[field] ?? {
                ...recordHlc(before.settings),
                wall: before.settings.fieldUpdatedAt?.[field] ?? recordHlc(before.settings).wall,
              })
            : clock;
        }
        Object.assign(result, { fieldHlc });
      }
      return result;
    });
    const unchanged = stampedRows.every((row, index) => row === candidateRows[index]);
    if (!unchanged) put(state, collection, stampedRows);
  }
  return { state, clock };
}
type Entries = Record<string, [number, number, number, string]>;
/**
 * Ledger entries this action changed get the action's clock, so they win the
 * key-by-key merge; unchanged ones keep theirs. A key that disappeared (an undo
 * restoring an older map) comes back as a cleared tombstone, because a missing
 * key would let any peer's copy of the entry return.
 */
function stampEntries(before: unknown, after: unknown, clock: Hlc): Entries {
  const old = (before && typeof before === 'object' ? before : {}) as Entries;
  const next = (after && typeof after === 'object' ? after : {}) as Entries;
  const out: Entries = {};
  for (const key of [...new Set([...Object.keys(old), ...Object.keys(next)])].sort()) {
    const entry = next[key];
    if (entry && sameValue(entry, old[key])) out[key] = entry;
    else if (entry || old[key]?.[0] !== 0) out[key] = [entry ? entry[0] : 0, clock.wall, clock.counter, clock.device];
    else out[key] = old[key]!;
  }
  return out;
}
/** UTF-8 bytes without TextEncoder (the PC QuickJS runtime has none). */
export function jsonBytes(value: unknown): number {
  const text = JSON.stringify(value);
  let bytes = 0;
  for (let i = 0; i < text.length; i++) {
    const code = text.charCodeAt(i);
    if (code < 0x80) bytes++;
    else if (code < 0x800) bytes += 2;
    else if (
      code >= 0xd800 &&
      code <= 0xdbff &&
      i + 1 < text.length &&
      text.charCodeAt(i + 1) >= 0xdc00 &&
      text.charCodeAt(i + 1) <= 0xdfff
    ) {
      bytes += 4;
      i++;
    } else bytes += 3;
  }
  return bytes;
}
/** Local history limits. The PC keeps history in its own file, but a phone stores it with the state. */
export const MAX_CHECKPOINTS = 6;
export const MAX_CHECKPOINT_BYTES = 3_000_000;
export const MAX_JOURNAL_ENTRIES = 300;
export const MAX_JOURNAL_BYTES = 1_000_000;

/**
 * The newest `count` items whose JSON array fits in `bytes`. Each item is
 * measured once, newest first, so this is linear in the input; the brackets
 * and separating commas are counted, so the result's JSON never exceeds `bytes`.
 */
function bounded<T>(items: T[], count: number, bytes: number): T[] {
  const recent = items.slice(-count);
  let total = 2; // "[" and "]"
  let start = recent.length;
  for (let index = recent.length - 1; index >= 0; index--) {
    const size = jsonBytes(recent[index]) + (index === recent.length - 1 ? 0 : 1);
    if (total + size > bytes) break;
    total += size;
    start = index;
  }
  return recent.slice(start);
}

/**
 * The calendar day of `at` in `tz`, as YYYY-MM-DD. An unknown zone (or a
 * runtime without Intl) falls back to this device's local day.
 */
export function localDayKey(at: number, tz?: string): string {
  const pad = (value: number) => String(value).padStart(2, '0');
  if (tz) {
    try {
      const parts = new Intl.DateTimeFormat('en-CA', {
        timeZone: tz,
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
      }).formatToParts(new Date(at));
      const part = (type: string) => Number(parts.find((item) => item.type === type)?.value);
      const [year, month, day] = [part('year'), part('month'), part('day')];
      if (Number.isInteger(year) && Number.isInteger(month) && Number.isInteger(day))
        return `${String(year).padStart(4, '0')}-${pad(month)}-${pad(day)}`;
    } catch {
      // An invalid zone falls through to the device's own day.
    }
  }
  const local = new Date(at);
  return `${String(local.getFullYear()).padStart(4, '0')}-${pad(local.getMonth() + 1)}-${pad(local.getDate())}`;
}
/** A history cut to the current limits: for one saved by a version with larger ones. */
export function boundHistory(history: LocalHistory): LocalHistory {
  const checkpoints = bounded(history.checkpoints, MAX_CHECKPOINTS, MAX_CHECKPOINT_BYTES);
  const journal = bounded(history.journal, MAX_JOURNAL_ENTRIES, MAX_JOURNAL_BYTES);
  return checkpoints.length === history.checkpoints.length && journal.length === history.journal.length
    ? history
    : { ...history, checkpoints, journal };
}
export function checkpoint(
  history: LocalHistory,
  state: AppState,
  label: string,
  at: number,
  id: string,
): LocalHistory {
  return {
    ...history,
    checkpoints: bounded([...history.checkpoints, { id, at, label, state }], MAX_CHECKPOINTS, MAX_CHECKPOINT_BYTES),
  };
}
export function recordAction(
  history: LocalHistory,
  before: AppState,
  after: AppState,
  label: string,
  at: number,
  id: string,
): LocalHistory {
  const changes = diffState(before, after);
  if (!changes.length && before.schemaVersion === after.schemaVersion) return history;
  const first = changes.find((change) => change.collection === 'games') ?? changes[0];
  const name = first?.after?.name ?? first?.before?.name ?? first?.collection;
  const actionLabel =
    label === 'Edit'
      ? `${first?.after?.deleted && !first.before?.deleted ? 'Delete' : !first?.before ? 'Add' : 'Edit'}: ${name}`
      : label;
  return {
    ...history,
    journal: bounded(
      [...history.journal, { id, at, label: actionLabel, changes }],
      MAX_JOURNAL_ENTRIES,
      MAX_JOURNAL_BYTES,
    ),
  };
}
/** New tombstones remove rows created since the checkpoint. The caller stamps ALL differences. */
export function restoreCheckpoint(current: AppState, saved: AppState): AppState {
  const result = { ...saved };
  for (const collection of RECORD_COLLECTIONS) {
    const wanted = new Set(rows(saved, collection).map(rowId));
    put(result, collection, [
      ...rows(saved, collection),
      ...rows(current, collection)
        .filter((row) => !wanted.has(rowId(row)))
        .map((row) => ({ ...row, deleted: true })),
    ]);
  }
  return result;
}
/** Conditional inverse, per field. Later actions protect even fields set back to the same value. */
/**
 * Undo of a compact ledger change, entry by entry: an entry a later action
 * touched, or that changed since (a sync), is left alone; an entry the action
 * created becomes a cleared tombstone, so no peer can bring it back. The
 * caller's stampChanges gives every restored entry a fresh clock.
 */
function undoLedgerChange(live: Row, change: RecordChange, later: JournalEntry[]): Row {
  const protectedKeys = new Set(
    later.flatMap((action) =>
      action.changes
        .filter((item) => item.collection === 'achievementLedgers' && item.id === change.id)
        .flatMap((item) => [...Object.keys(entriesOf(item.before)), ...Object.keys(entriesOf(item.after))]),
    ),
  );
  const before = entriesOf(change.before);
  const after = entriesOf(change.after);
  const entries = { ...entriesOf(live) };
  for (const key of Object.keys(after)) {
    if (protectedKeys.has(key) || !sameValue(entries[key], after[key])) continue;
    entries[key] = before[key] ?? [0, after[key]![1], after[key]![2], after[key]![3]];
  }
  return { ...live, e: entries };
}
export function undoAction(current: AppState, entry: JournalEntry, later: JournalEntry[] = []): AppState {
  const result = { ...current };
  for (const change of entry.changes) {
    const list = rows(result, change.collection).slice();
    if (change.collection === 'achievementLedgers') {
      const at = list.findIndex((row) => rowId(row) === change.id);
      if (at >= 0) {
        list[at] = undoLedgerChange(list[at]!, change, later);
        put(result, change.collection, list);
      }
      continue;
    }
    const index = list.findIndex((row) => rowId(row) === change.id);
    const live = list[index];
    const protectedFields = new Set(
      later.flatMap((action) =>
        action.changes
          .filter((item) => item.collection === change.collection && item.id === change.id)
          .flatMap((item) =>
            [...new Set([...Object.keys(body(item.before) ?? {}), ...Object.keys(body(item.after) ?? {})])].filter(
              (field) => !sameValue(item.before?.[field], item.after?.[field]),
            ),
          ),
      ),
    );
    if (!change.before) {
      // A later edit to a newly created item keeps that item.
      if (live && !protectedFields.size && sameValue(body(live), body(change.after)))
        list[index] = { ...live, deleted: true };
    } else if (!live) {
      if (!protectedFields.size) list.push(change.before);
    } else {
      // A tombstone slimmed after 90 days still holds its original deletion clock: rebuild the
      // pre-slim snapshot from the journal's `after` before restoring deleted fields, keeping the
      // live clock metadata so synced peers still accept the restore.
      const sameTombstone =
        live.deleted === true && change.after?.deleted === true && sameValue(recordHlc(live), recordHlc(change.after));
      const base: Row = sameTombstone
        ? { ...change.after, hlc: live.hlc, updatedAt: live.updatedAt, deviceId: live.deviceId }
        : live;
      const restored = { ...base };
      for (const field of new Set([...Object.keys(change.before), ...Object.keys(change.after ?? {})])) {
        if (
          META.has(field) ||
          field === 'id' ||
          protectedFields.has(field) ||
          sameValue(change.before[field], change.after?.[field])
        )
          continue;
        if (!sameValue(base[field], change.after?.[field])) continue;
        if (field in change.before) restored[field] = change.before[field];
        else delete restored[field];
      }
      list[index] = restored;
    }
    put(result, change.collection, list);
  }
  return result;
}
