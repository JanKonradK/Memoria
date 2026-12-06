import { useEffect, useMemo, useState } from 'react';
import { CatalogAchievementSchema, VERSION_PATTERN, isAchievementGame, type CatalogAchievement } from '@memoria/shared';

/** One lazy chunk per game; nothing loads until a view asks for it. */
const files = import.meta.glob<{ default: unknown }>('./achievements/*.json');

export interface LoadedAchievementCatalog {
  key: string;
  categories: string[];
  /** The validated entries; each `cat` resolves to `categories`. */
  achievements: CatalogAchievement[];
  reviewed: string | null;
  /** The first version whose missables were reviewed by hand, or null. */
  tierAFrom: string | null;
  /** Entries the file carried that failed validation and were left out. */
  skipped: number;
  error: string;
}

const cache = new Map<string, LoadedAchievementCatalog>();
const pending = new Map<string, Promise<LoadedAchievementCatalog>>();

const empty = (key: string, error = ''): LoadedAchievementCatalog => ({
  key,
  categories: [],
  achievements: [],
  reviewed: null,
  tierAFrom: null,
  skipped: 0,
  error,
});

/** A catalog already loaded this session, without waiting. */
export function cachedAchievementCatalog(key: string): LoadedAchievementCatalog | undefined {
  return cache.get(key);
}

/**
 * The bundled achievement catalog of one game, validated entry by entry so one
 * bad row costs only itself. Loaded once per session; a game without a
 * catalog gives an empty one, and a failed load is not cached so a later call
 * retries.
 */
export function loadAchievementCatalog(key: string): Promise<LoadedAchievementCatalog> {
  const hit = cache.get(key);
  if (hit) return Promise.resolve(hit);
  const inFlight = pending.get(key);
  if (inFlight) return inFlight;
  const load = isAchievementGame(key) ? files[`./achievements/${key}.json`] : undefined;
  if (!load) {
    const none = empty(key);
    cache.set(key, none);
    return Promise.resolve(none);
  }
  const promise = load()
    .then((module) => {
      const raw = module.default as {
        reviewed?: unknown;
        tierAFrom?: unknown;
        categories?: unknown;
        achievements?: unknown;
      };
      const categories = Array.isArray(raw?.categories)
        ? raw.categories.map((name) => (typeof name === 'string' && name.trim() ? name : 'Other'))
        : [];
      const items = Array.isArray(raw?.achievements) ? raw.achievements : [];
      const achievements: CatalogAchievement[] = [];
      const seen = new Set<string>();
      let skipped = 0;
      for (const item of items) {
        const parsed = CatalogAchievementSchema.safeParse(item);
        const badCategory =
          parsed.success && typeof parsed.data.cat === 'number' && parsed.data.cat >= categories.length;
        if (!parsed.success || badCategory || seen.has(parsed.data.id)) skipped++;
        else {
          seen.add(parsed.data.id);
          achievements.push(parsed.data);
        }
      }
      const loaded: LoadedAchievementCatalog = {
        key,
        categories,
        achievements,
        reviewed: typeof raw?.reviewed === 'string' ? raw.reviewed : null,
        tierAFrom: typeof raw?.tierAFrom === 'string' && VERSION_PATTERN.test(raw.tierAFrom) ? raw.tierAFrom : null,
        skipped,
        error: '',
      };
      cache.set(key, loaded);
      return loaded;
    })
    .catch(() => empty(key, 'The achievement list could not be loaded.'))
    .finally(() => pending.delete(key));
  pending.set(key, promise);
  return promise;
}

/** The catalogs of `keys` by key; each appears once loaded. */
export function useAchievementCatalogs(
  keys: readonly (string | null | undefined)[],
): Record<string, LoadedAchievementCatalog> {
  // A new array with the same keys must not reload, so everything keys on this string.
  const signature = [...new Set(keys.filter((key): key is string => Boolean(key)))].sort().join('\n');
  const wanted = useMemo(() => (signature ? signature.split('\n') : []), [signature]);
  const [loaded, setLoaded] = useState<Record<string, LoadedAchievementCatalog>>({});
  useEffect(() => {
    let live = true;
    for (const key of wanted) {
      if (cache.has(key)) continue;
      void loadAchievementCatalog(key).then((catalog) => {
        if (live) setLoaded((current) => ({ ...current, [key]: catalog }));
      });
    }
    return () => {
      live = false;
    };
  }, [wanted]);
  return useMemo(() => {
    const out: Record<string, LoadedAchievementCatalog> = {};
    for (const key of wanted) {
      const catalog = cache.get(key) ?? loaded[key];
      if (catalog) out[key] = catalog;
    }
    return out;
  }, [wanted, loaded]);
}

/** One game's catalog; null until it has loaded (or when `key` is null). */
export function useAchievementCatalog(key: string | null | undefined): LoadedAchievementCatalog | null {
  const catalogs = useAchievementCatalogs([key]);
  return key ? (catalogs[key] ?? null) : null;
}
