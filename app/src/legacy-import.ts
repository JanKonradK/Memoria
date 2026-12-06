/**
 * Data from builds before the last rename, and repairs for data old builds
 * wrote. None of it is on the startup path: the store imports this module only
 * when there is no current document to read, when a load finds something to
 * repair, when Clear has legacy keys to remove, and, once per load while the
 * app idles, to purge retired credentials.
 */

import { get as idbGet, keys as idbKeys } from 'idb-keyval';
import { presetForGame, type AppState } from '@memoria/shared';

/**
 * Every key this store has shipped under, newest first. The app has been renamed
 * twice and this is the user's ONLY copy of their data — a rename that dropped
 * it would silently look like a first run.
 */
export const LEGACY_IDB_KEYS = ['void-state', 'technogg-state'] as const;

/** How many real games a candidate document holds — the tie-breaker below. */
export function countTrackedGames(document: unknown): number {
  if (!document || typeof document !== 'object') return 0;
  const games = (document as { games?: unknown }).games;
  if (!Array.isArray(games)) return 0;
  return games.filter((game) => game && typeof game === 'object' && !(game as { deleted?: boolean }).deleted).length;
}

/**
 * Legacy documents this build can still adopt, richest first.
 *
 * Builds that had accounts stored each identity under a SUFFIXED key —
 * `void-state::user:<id>` — and left the bare key for local mode only. Accounts
 * are gone, but a user upgrading from one of those builds may have their only
 * copy under a suffix, and reading just the bare key would show them an empty
 * first run while their real data sat one key away. That is silent data loss,
 * so the suffixes are enumerated rather than assumed absent.
 */
export async function legacyCandidates(): Promise<Array<{ key: IDBValidKey; value: unknown }>> {
  // Unscoped keys first, newest name first. The bare key is what LOCAL mode
  // wrote, and local mode is what this build is — a suffixed key belongs to a
  // signed-in identity the product no longer has a concept of. Ranking these by
  // richness instead would let a stale account document outrank the very
  // document this install has been writing all along.
  const unscoped: Array<{ key: IDBValidKey; value: unknown }> = [];
  for (const legacyKey of LEGACY_IDB_KEYS) {
    const value = await idbGet(legacyKey);
    if (value !== undefined) unscoped.push({ key: legacyKey, value });
  }

  let stored: IDBValidKey[] = [];
  try {
    stored = await idbKeys();
  } catch {
    // Enumeration is best-effort; the bare keys above are still handled.
    return unscoped;
  }

  const scoped: Array<{ key: IDBValidKey; value: unknown }> = [];
  for (const key of stored) {
    if (typeof key !== 'string') continue;
    if (!LEGACY_IDB_KEYS.some((legacyKey) => key.startsWith(`${legacyKey}::`))) continue;
    const value = await idbGet(key);
    if (value !== undefined) scoped.push({ key, value });
  }

  // Among identities there is no principled winner, so pick the fullest and
  // break ties by key — the same device then always resolves the same way.
  scoped.sort(
    (a, b) => countTrackedGames(b.value) - countTrackedGames(a.value) || String(a.key).localeCompare(String(b.key)),
  );
  return [...unscoped, ...scoped];
}

/**
 * One-time purge of the retired local secret store.
 *
 * Discord and Telegram support is gone, but the credentials that feature kept
 * were PLAINTEXT in localStorage — a Discord webhook URL and a Telegram bot
 * token. Deleting the code without deleting the data would leave live,
 * long-lived credentials sitting on disk indefinitely for every existing user,
 * which is a worse outcome than the feature existing. Cheap and idempotent, so
 * it runs on every load rather than needing a migration flag.
 */
export const RETIRED_SECRET_KEYS = ['void-local-secrets-v1', 'technogg-local-secrets-v1'];

export function purgeRetiredSecrets(): void {
  if (typeof localStorage === 'undefined') return;
  try {
    // Accounts are gone, but their identity-suffixed keys (`base::user:abc`)
    // can still be on disk from an earlier signed-in install — match those too.
    for (const key of Object.keys(localStorage)) {
      if (RETIRED_SECRET_KEYS.some((base) => key === base || key.startsWith(`${base}::`))) {
        localStorage.removeItem(key);
      }
    }
  } catch {
    // Private-mode or quota-locked storage: nothing to purge that we can reach.
  }
}

/** A Genshin game still wearing the old "GI" badge or the cream palette. */
export function hasLegacyGenshinBadge(game: AppState['games'][number]): boolean {
  if (presetForGame(game)?.key !== 'genshin') return false;
  return game.short.toLowerCase() === 'gi' || game.color.toLowerCase() === '#fefef3';
}

export function migrateGenshinBadge(state: AppState, at = Date.now()): { state: AppState; repaired: boolean } {
  let repaired = false;
  const games = state.games.map((game) => {
    if (!hasLegacyGenshinBadge(game)) return game;
    const legacyBadge = game.short.toLowerCase() === 'gi';
    const legacyPalette = game.color.toLowerCase() === '#fefef3';
    repaired = true;
    return {
      ...game,
      ...(legacyBadge ? { short: 'Genshin' } : {}),
      ...(legacyPalette ? { color: '#f8efdb', color2: '#d8c9b4' } : {}),
      updatedAt: at,
    };
  });
  // The cream palette shipped at the current schema version, so the versioned
  // migration cannot see it. Delete these repairs after the install base turns over.
  return repaired ? { state: { ...state, games }, repaired } : { state, repaired };
}

/**
 * Games made before preset keys existed carry none, so their logos had no
 * artwork and their names no title face. Stamp the key once, and fill the face
 * in that same pass only: after that the key is there, so a face the player
 * later clears on purpose stays cleared.
 */
export function migrateLegacyIdentity(state: AppState, at = Date.now()): { state: AppState; repaired: boolean } {
  let repaired = false;
  const games = state.games.map((game) => {
    if (game.deleted || game.presetKey) return game;
    const preset = presetForGame(game);
    if (!preset) return game;
    repaired = true;
    return {
      ...game,
      presetKey: preset.key,
      ...(!game.titleFont && preset.titleFont ? { titleFont: preset.titleFont } : {}),
      updatedAt: Math.max(at, game.updatedAt + 1),
    };
  });
  return repaired ? { state: { ...state, games }, repaired } : { state, repaired };
}
