import { useEffect, useMemo, useState } from 'react';
import { CatalogQuestSchema, catalogLine, type CatalogQuest, type QuestLine } from '@memoria/shared';

/** One lazy chunk per preset; nothing loads until a page asks for it. */
const files = import.meta.glob<{ default: unknown }>('./quests/*.json');

export interface LoadedCatalog {
  key: string;
  /** The validated catalog entries, for the tree and Today. */
  quests: CatalogQuest[];
  /** The same entries as Quests-page lines. */
  lines: QuestLine[];
  reviewed: string | null;
  /** Entries the file carried that failed validation and were left out. */
  skipped: number;
  error: string;
}

const cache = new Map<string, LoadedCatalog>();
const pending = new Map<string, Promise<LoadedCatalog>>();

const empty = (key: string, error = ''): LoadedCatalog => ({
  key,
  quests: [],
  lines: [],
  reviewed: null,
  skipped: 0,
  error,
});

/** A catalog already loaded this session, without waiting. */
export function cachedQuestCatalog(key: string): LoadedCatalog | undefined {
  return cache.get(key);
}

/**
 * The bundled catalog of one preset, validated quest by quest so one bad entry
 * costs only itself. Loaded once per session; a preset without a catalog gives
 * an empty one, and a failed load is not cached so a later call retries.
 */
export function loadQuestCatalog(key: string): Promise<LoadedCatalog> {
  const hit = cache.get(key);
  if (hit) return Promise.resolve(hit);
  const inFlight = pending.get(key);
  if (inFlight) return inFlight;
  const load = files[`./quests/${key}.json`];
  if (!load) {
    const none = empty(key);
    cache.set(key, none);
    return Promise.resolve(none);
  }
  const promise = load()
    .then((module) => {
      const raw = module.default as { reviewed?: unknown; quests?: unknown };
      const items = Array.isArray(raw?.quests) ? raw.quests : [];
      const quests: CatalogQuest[] = [];
      const seen = new Set<string>();
      let skipped = 0;
      for (const item of items) {
        const parsed = CatalogQuestSchema.safeParse(item);
        if (!parsed.success || seen.has(parsed.data.id)) skipped++;
        else {
          seen.add(parsed.data.id);
          quests.push(parsed.data);
        }
      }
      const loaded: LoadedCatalog = {
        key,
        quests,
        lines: quests.map(catalogLine),
        reviewed: typeof raw?.reviewed === 'string' ? raw.reviewed : null,
        skipped,
        error: '',
      };
      cache.set(key, loaded);
      return loaded;
    })
    .catch(() => empty(key, 'The quest list could not be loaded.'))
    .finally(() => pending.delete(key));
  pending.set(key, promise);
  return promise;
}

/** The catalogs of `keys` by key; each appears once loaded. */
export function useQuestCatalogs(keys: readonly (string | null | undefined)[]): Record<string, LoadedCatalog> {
  // A new array with the same keys must not reload, so everything keys on this string.
  const signature = [...new Set(keys.filter((key): key is string => Boolean(key)))].sort().join('\n');
  const wanted = useMemo(() => (signature ? signature.split('\n') : []), [signature]);
  const [loaded, setLoaded] = useState<Record<string, LoadedCatalog>>({});
  useEffect(() => {
    let live = true;
    for (const key of wanted) {
      if (cache.has(key)) continue;
      void loadQuestCatalog(key).then((catalog) => {
        if (live) setLoaded((current) => ({ ...current, [key]: catalog }));
      });
    }
    return () => {
      live = false;
    };
  }, [wanted]);
  return useMemo(() => {
    const out: Record<string, LoadedCatalog> = {};
    for (const key of wanted) {
      const catalog = cache.get(key) ?? loaded[key];
      if (catalog) out[key] = catalog;
    }
    return out;
  }, [wanted, loaded]);
}

/** One preset's catalog; null until it has loaded (or when `key` is null). */
export function useQuestCatalog(key: string | null | undefined): LoadedCatalog | null {
  const catalogs = useQuestCatalogs([key]);
  return key ? (catalogs[key] ?? null) : null;
}
