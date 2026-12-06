import { compareHlc } from './hlc';
import type { AchievementCode, AchievementEntry, AchievementLedger, AppState, Hlc, QuestState } from './types';

/** The one ledger row of an account (game row). */
export function achievementLedgerId(gameId: string): string {
  return `ach:${gameId}`;
}

/** Achievement ids: what an `ach:<id>` node ref carries. */
export const ACHIEVEMENT_ID_PATTERN = /^[^|\s]{1,120}$/;

const STATE_CODES: Record<QuestState, AchievementCode> = { done: 1, skipped: 2, partial: 3 };
const CODE_STATES: Record<AchievementCode, QuestState | null> = { 0: null, 1: 'done', 2: 'skipped', 3: 'partial' };

export function achievementCode(state: QuestState | null): AchievementCode {
  return state == null ? 0 : STATE_CODES[state];
}

export function achievementCodeState(code: AchievementCode): QuestState | null {
  return CODE_STATES[code] ?? null;
}

export function entryClock(entry: AchievementEntry): Hlc {
  return { wall: entry[1], counter: entry[2], device: entry[3] };
}

/**
 * The order entries merge by: their clock, then the lower state code, so a
 * clear (0) wins a tie. A total order, which makes the key-by-key merge
 * commutative, associative and idempotent.
 */
export function compareEntries(a: AchievementEntry, b: AchievementEntry): number {
  return compareHlc(entryClock(a), entryClock(b)) || b[0] - a[0];
}

/** Key-by-key last-write-wins; keys are sorted so the result is the same object shape everywhere. */
export function mergeEntries(
  a: Record<string, AchievementEntry>,
  b: Record<string, AchievementEntry>,
): Record<string, AchievementEntry> {
  const merged = new Map<string, AchievementEntry>(Object.entries(a));
  for (const [key, entry] of Object.entries(b)) {
    const current = merged.get(key);
    if (!current || compareEntries(entry, current) > 0) merged.set(key, entry);
  }
  return Object.fromEntries([...merged].sort(([x], [y]) => (x < y ? -1 : x > y ? 1 : 0)));
}

export function findLedger(state: Pick<AppState, 'achievementLedgers'>, gameId: string): AchievementLedger | undefined {
  const id = achievementLedgerId(gameId);
  return (state.achievementLedgers ?? []).find((ledger) => ledger.id === id);
}

/** Where a player stands on one achievement; null when never marked, cleared, or its ledger is deleted. */
export function achievementState(
  state: Pick<AppState, 'achievementLedgers'>,
  gameId: string,
  achId: string,
): QuestState | null {
  const ledger = findLedger(state, gameId);
  if (!ledger || ledger.deleted) return null;
  const entry = Object.prototype.hasOwnProperty.call(ledger.e, achId) ? ledger.e[achId] : undefined;
  return entry ? achievementCodeState(entry[0]) : null;
}
