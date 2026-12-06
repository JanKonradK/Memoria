import { z } from 'zod';
import type { PublicFeedEvent } from './event-feed';
import { QUEST_ID_PATTERN, type CatalogQuest } from './quests';
import {
  ACHIEVEMENT_FAMILY_PATTERN,
  VERSION_PATTERN,
  isTrustedLink,
  type CatalogAchievement,
} from './achievement-catalog';

/**
 * The always-loaded link index of one game: what the tree, Today and the
 * calendar need to badge a row without loading the lazy quest catalogs.
 * Built at release time from the feed and the catalogs (scripts/build-link-index.mjs).
 *
 * - `r` the feed revision it was built from; an app holding a newer feed rebuilds `e` itself.
 * - `q` quest id → [linked achievements, of them Tier A missables (`grant: 'action'`)].
 * - `f` event family → [linked achievements, of them Tier A missables].
 * - `e` feed sourceKey → the quest, or `quest|part`, it rewards.
 * - `tierAFrom` the first version whose missables were reviewed by hand.
 *
 * Only trusted links (`conf: 'data' | 'curated'`) are counted.
 */
export interface LinkIndex {
  v: 1;
  r: string;
  q: Record<string, [number, number]>;
  f: Record<string, [number, number]>;
  e: Record<string, string>;
  tierAFrom?: string;
}

const counts = z.tuple([z.number().int().min(0), z.number().int().min(0)]);
const questRef = z.string().regex(/^[a-z0-9][a-z0-9-]{0,119}(?:\|[^|]{1,60})?$/);

export const LinkIndexSchema = z.object({
  v: z.literal(1),
  r: z.string().min(1).max(80),
  q: z.record(z.string().regex(QUEST_ID_PATTERN), counts),
  f: z.record(z.string().regex(ACHIEVEMENT_FAMILY_PATTERN), counts),
  e: z.record(z.string().min(1).max(300), questRef),
  tierAFrom: z.string().regex(VERSION_PATTERN).optional(),
});

/** Sorted keys, so the same input always gives byte-identical JSON. */
function sorted<T>(entries: [string, T][]): Record<string, T> {
  return Object.fromEntries(entries.sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
}

export interface LinkIndexOptions {
  /** The game's achievement catalog, for the `q` and `f` counts. */
  achievements?: readonly Pick<CatalogAchievement, 'id' | 'quest' | 'part' | 'family' | 'grant' | 'conf'>[];
  tierAFrom?: string;
}

function bump(counts: Map<string, [number, number]>, key: string, tierA: boolean): void {
  const entry = counts.get(key) ?? [0, 0];
  entry[0]++;
  if (tierA) entry[1]++;
  counts.set(key, entry);
}

/**
 * The link index for one game. Links to a quest or part the catalog does not
 * have are reported in `missing` (feed sourceKeys, and `ach:<id>` for
 * achievements) and left out, never guessed.
 */
export function buildLinkIndex(
  game: string,
  revision: string,
  events: readonly Pick<PublicFeedEvent, 'game' | 'sourceKey' | 'quest'>[],
  quests: readonly Pick<CatalogQuest, 'id' | 'parts'>[],
  options: LinkIndexOptions = {},
): { index: LinkIndex; missing: string[] } {
  const catalog = new Map(quests.map((quest) => [quest.id, new Set(quest.parts.map((part) => part.id))]));
  const links: [string, string][] = [];
  const missing: string[] = [];
  for (const event of events) {
    if (event.game !== game || !event.quest) continue;
    const parts = catalog.get(event.quest.id);
    if (!parts || (event.quest.part != null && !parts.has(event.quest.part))) {
      missing.push(event.sourceKey);
      continue;
    }
    links.push([event.sourceKey, event.quest.part != null ? `${event.quest.id}|${event.quest.part}` : event.quest.id]);
  }
  const byQuest = new Map<string, [number, number]>();
  const byFamily = new Map<string, [number, number]>();
  for (const ach of options.achievements ?? []) {
    if (!isTrustedLink(ach)) continue;
    const tierA = ach.grant === 'action';
    if (ach.quest != null) {
      const parts = catalog.get(ach.quest);
      if (!parts || (ach.part != null && !parts.has(ach.part))) missing.push(`ach:${ach.id}`);
      else bump(byQuest, ach.quest, tierA);
    }
    if (ach.family != null) bump(byFamily, ach.family, tierA);
  }
  const index: LinkIndex = {
    v: 1,
    r: revision,
    q: sorted([...byQuest]),
    f: sorted([...byFamily]),
    e: sorted(links),
  };
  if (options.tierAFrom) index.tierAFrom = options.tierAFrom;
  return { index, missing };
}
