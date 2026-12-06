import { assembleSlices, SLICE_KEYS } from '../src/state-slices';

/** The document a mocked IndexedDB holds: the sliced copy when there is one, else the single key. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function storedDocument(idb: Map<string, unknown>): any {
  return assembleSlices(SLICE_KEYS.map((key) => idb.get(key))) ?? idb.get('memoria-state');
}
