import { RECORD_COLLECTIONS, type AppState } from '@memoria/shared';

/**
 * The document on disk, one IndexedDB key per collection, so an edit rewrites
 * only the collections it touched instead of the whole document. The meta key
 * is written in the same transaction as the first full write, so its presence
 * means every slice is there.
 */
export const SLICE_META_KEY = 'memoria-s:meta';
export const SLICE_LAYOUT_VERSION = 1;

export type SliceField = Exclude<keyof AppState, 'schemaVersion'>;
/** Every synced collection plus settings, so a new collection gets its own key without a second list. */
export const SLICE_FIELDS: readonly SliceField[] = [...RECORD_COLLECTIONS, 'settings'];

export interface SliceMeta {
  layout: number;
  schemaVersion: number;
}

export const sliceKey = (field: SliceField): string => `memoria-s:${field}`;
export const SLICE_KEYS: readonly string[] = [SLICE_META_KEY, ...SLICE_FIELDS.map(sliceKey)];

/**
 * The entries to write for `next`: every collection whose reference differs
 * from `previous` (all of them when there is no previous), plus the meta key
 * on a full write or a schema change.
 */
export function dirtySlices(next: AppState, previous: AppState | null): Array<[string, unknown]> {
  const entries: Array<[string, unknown]> = [];
  for (const field of SLICE_FIELDS) {
    if (!previous || next[field] !== previous[field]) entries.push([sliceKey(field), next[field]]);
  }
  if (!previous || next.schemaVersion !== previous.schemaVersion) {
    entries.push([SLICE_META_KEY, { layout: SLICE_LAYOUT_VERSION, schemaVersion: next.schemaVersion }]);
  }
  return entries;
}

/** The document from the values read for SLICE_KEYS, in that order; undefined when there is no sliced copy. */
export function assembleSlices(values: readonly unknown[]): Record<string, unknown> | undefined {
  const meta = values[0] as SliceMeta | undefined;
  if (!meta || typeof meta !== 'object' || typeof meta.schemaVersion !== 'number') return undefined;
  const document: Record<string, unknown> = { schemaVersion: meta.schemaVersion };
  SLICE_FIELDS.forEach((field, index) => {
    const value = values[index + 1];
    if (value !== undefined) document[field] = value;
  });
  return document;
}
