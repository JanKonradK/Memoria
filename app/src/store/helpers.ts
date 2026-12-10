import {
  sameValue,
  settingsFieldClocks,
  completionId,
  type ActionProvenance,
  type AppState,
  type Completion,
  type ObservationProvenance,
  type Settings,
  type SettingsField,
} from '@memoria/shared';

export function now(): number {
  return Date.now();
}

export function clampInt(value: number, max: number): number | undefined {
  return Number.isFinite(value) ? Math.min(max, Math.max(0, Math.round(value))) : undefined;
}

export function sameJson(left: unknown, right: unknown): boolean {
  try {
    return sameValue(left, right);
  } catch {
    return false;
  }
}

export function upsert<T extends { id: string }>(list: T[], item: T): T[] {
  const i = list.findIndex((x) => x.id === item.id);
  if (i < 0) return [...list, item];
  const next = list.slice();
  next[i] = item;
  return next;
}

export function patchIn<T extends { id: string; updatedAt: number }>(
  list: T[],
  id: string,
  patch: Partial<T>,
  at = now(),
): T[] {
  return list.map((x) => (x.id === id ? { ...x, ...patch, updatedAt: at } : x));
}

export function tombstone<T extends { id: string; updatedAt: number; deleted?: boolean }>(
  list: T[],
  match: (x: T) => boolean,
  at = now(),
): T[] {
  return list.map((x) => (match(x) ? { ...x, deleted: true, updatedAt: at } : x));
}

export type EntityCollectionKey =
  | 'games'
  | 'resources'
  | 'tasks'
  | 'completions'
  | 'chips'
  | 'events'
  | 'alertRules'
  | 'reminders'
  | 'questMarks'
  | 'customQuests'
  | 'notes';

export function patchEntity<K extends EntityCollectionKey>(
  state: AppState,
  key: K,
  id: string,
  patch: Partial<AppState[K][number]>,
  at = now(),
): AppState {
  const list = state[key] as Array<AppState[K][number] & { id: string; updatedAt: number }>;
  return { ...state, [key]: patchIn(list, id, patch, at) };
}

export function tombstoneEntity<K extends EntityCollectionKey>(
  state: AppState,
  key: K,
  match: string | ((item: AppState[K][number]) => boolean),
  at = now(),
): AppState {
  const list = state[key] as Array<AppState[K][number] & { id: string; updatedAt: number; deleted?: boolean }>;
  const predicate = typeof match === 'string' ? (item: { id: string }) => item.id === match : match;
  return { ...state, [key]: tombstone(list, predicate, at) };
}

export function patchSettings(state: AppState, patch: Partial<Settings>, at = now(), touchFields = false): AppState {
  const baseClocks = settingsFieldClocks(state.settings);
  const fieldUpdatedAt = touchFields
    ? {
        ...baseClocks,
        ...Object.fromEntries(
          Object.keys(patch)
            .filter(
              (field): field is SettingsField =>
                field !== 'updatedAt' && field !== 'deleted' && field !== 'fieldUpdatedAt',
            )
            .map((field) => [field, at]),
        ),
      }
    : baseClocks;
  return {
    ...state,
    settings: {
      ...state.settings,
      ...patch,
      updatedAt: at,
      fieldUpdatedAt,
    },
  };
}

export function manualCompletion(
  taskId: string,
  periodKey: string,
  done: boolean,
  at: number,
  extra?: Partial<Completion>,
): Completion {
  return {
    id: completionId(taskId, periodKey),
    taskId,
    periodKey,
    done,
    updatedAt: at,
    provenance: { kind: 'manual', observedAt: at, importedAt: at },
    ...extra,
  };
}

/** How a reading's provenance is told to a shared action. */
export function actionProvenance(provenance: ObservationProvenance | undefined): ActionProvenance {
  if (!provenance || provenance.kind === 'manual' || provenance.kind === 'estimate') return { via: 'ui' };
  return {
    via: provenance.kind === 'screenshot' ? 'ocr' : 'connector',
    observedAt: provenance.observedAt,
    ...(provenance.provider ? { provider: provenance.provider } : {}),
  };
}
