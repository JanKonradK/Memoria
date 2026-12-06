import {
  buildLinkIndex,
  type AchievementGameKey,
  type CatalogQuest,
  type LinkIndex,
  type PublicFeedEvent,
} from '@memoria/shared';
import genshin from './links/genshin.json' with { type: 'json' };
import hsr from './links/hsr.json' with { type: 'json' };
import wuwa from './links/wuwa.json' with { type: 'json' };
import zzz from './links/zzz.json' with { type: 'json' };

/**
 * The always-loaded link indexes (~0.5–2 KB gzipped each), built at release
 * time by scripts/build-link-index.mjs and checked there, so they are trusted
 * here without a second validation on the startup path.
 */
const trusted = (raw: unknown) => raw as LinkIndex;
const INDEXES: Readonly<Record<AchievementGameKey, LinkIndex>> = {
  genshin: trusted(genshin),
  hsr: trusted(hsr),
  zzz: trusted(zzz),
  wuwa: trusted(wuwa),
};

type FeedLink = Pick<PublicFeedEvent, 'game' | 'sourceKey' | 'quest'>;

const rebuilt = new Map<
  string,
  { revision: string; events: readonly FeedLink[]; quests: readonly CatalogQuest[]; index: LinkIndex }
>();

/**
 * The link index of a game. When the app holds a newer feed than the one the
 * index was built from (`remoteFeedRevision !== index.r`) and has its events
 * and the quest catalog at hand, the event links `e` are rebuilt from them in
 * memory; the achievement counts stay as bundled.
 */
export function getLinkIndex(
  presetKey: string | null | undefined,
  remoteFeedRevision?: string | null,
  events?: readonly FeedLink[],
  quests?: readonly CatalogQuest[],
): LinkIndex | null {
  const bundled = presetKey ? INDEXES[presetKey as AchievementGameKey] : undefined;
  if (!bundled) return null;
  if (!remoteFeedRevision || remoteFeedRevision === bundled.r || !events || !quests) return bundled;
  const hit = rebuilt.get(presetKey!);
  if (hit && hit.revision === remoteFeedRevision && hit.events === events && hit.quests === quests) return hit.index;
  const { index } = buildLinkIndex(presetKey!, remoteFeedRevision, events, quests);
  const next: LinkIndex = { ...bundled, r: remoteFeedRevision, e: index.e };
  rebuilt.set(presetKey!, { revision: remoteFeedRevision, events, quests, index: next });
  return next;
}
