import { z } from 'zod';
import { ACHIEVEMENT_ID_PATTERN, achievementState } from './achievements';
import { QUEST_ID_PATTERN, questMarkId, type QuestLine } from './quests';
import { compareVersions } from './tree';
import type { AppState, QuestState } from './types';

/**
 * The bundled achievement catalogs of the four tree games: facts only (the
 * game's own id, title, category, version and reward), plus links to catalog
 * quests where the game's data states them. Never wiki prose. Built by
 * scripts/build-achievement-catalogs.mjs into `app/src/data/achievements/<game>.json`
 * and loaded lazily; progress lives in the per-account `AchievementLedger`.
 */

export const ACHIEVEMENT_GAMES = ['genshin', 'hsr', 'zzz', 'wuwa'] as const;
export type AchievementGameKey = (typeof ACHIEVEMENT_GAMES)[number];

export function isAchievementGame(key: unknown): key is AchievementGameKey {
  return typeof key === 'string' && (ACHIEVEMENT_GAMES as readonly string[]).includes(key);
}

/**
 * The first version whose missable achievements have been reviewed by hand
 * (Tier A). Older quests honestly read "Missables not reviewed".
 */
export const TIER_A_FROM: Readonly<Record<AchievementGameKey, string>> = {
  genshin: '7.3',
  hsr: '4.8',
  zzz: '3.4',
  wuwa: '3.9',
};

export const VERSION_PATTERN = /^\d{1,3}(?:\.\d{1,3}){0,3}$/;

/** Numeric, segment by segment (4.10 is after 4.9): the tree's own ordering. */
export { compareVersions };

/** Whether content of `version` falls in the hand-reviewed range; an unknown version never does. */
export function isTierACovered(version: string | null | undefined, tierAFrom: string): boolean {
  if (version == null || !VERSION_PATTERN.test(version.trim())) return false;
  return compareVersions(version, tierAFrom) >= 0;
}

const text = (max: number) => z.string().trim().min(1).max(max);
export const ACHIEVEMENT_FAMILY_PATTERN = /^[a-z0-9]+:[a-z0-9-]{1,80}$/;

/**
 * One achievement. `cat` is an index into the catalog's `categories` (or the
 * name itself). Links: `quest`/`part`/`family` say what it belongs to, `grant`
 * how it is earned (`auto` comes with finishing the quest, `action` needs
 * something extra — a missable), and `conf` where the link came from: game
 * data or a hand review. Name-matched guesses never ship.
 */
export const CatalogAchievementSchema = z
  .object({
    id: z.string().regex(ACHIEVEMENT_ID_PATTERN),
    title: text(200),
    cat: z.union([z.number().int().min(0).max(999), text(120)]),
    ver: z.string().regex(VERSION_PATTERN).nullable().optional(),
    reward: z.number().int().min(0).max(10_000).optional(),
    hidden: z.literal(true).optional(),
    quest: z.string().regex(QUEST_ID_PATTERN).optional(),
    part: z.string().min(1).max(60).optional(),
    family: z.string().regex(ACHIEVEMENT_FAMILY_PATTERN).optional(),
    grant: z.enum(['auto', 'action']).optional(),
    conf: z.enum(['data', 'curated']).optional(),
    tip: text(200).optional(),
  })
  .superRefine((ach, ctx) => {
    if (ach.part != null && ach.quest == null)
      ctx.addIssue({ code: 'custom', path: ['part'], message: 'A part needs its quest.' });
    const linked = ach.quest != null || ach.family != null;
    if (linked && ach.conf == null)
      ctx.addIssue({ code: 'custom', path: ['conf'], message: 'A link needs its confidence.' });
    if (!linked && (ach.grant != null || ach.conf != null))
      ctx.addIssue({ code: 'custom', path: ['grant'], message: 'grant and conf describe a quest or family link.' });
  });

export const AchievementCatalogSchema = z
  .object({
    game: z.enum(ACHIEVEMENT_GAMES),
    reviewed: z.string().regex(/^\d{4}-\d{2}-\d{2}$/),
    /** Where the facts came from (repository@commit), for the next refresh. */
    source: z.string().max(600).optional(),
    tierAFrom: z.string().regex(VERSION_PATTERN).optional(),
    categories: z.array(text(120)).max(500),
    achievements: z.array(CatalogAchievementSchema).max(5000),
  })
  .superRefine((catalog, ctx) => {
    const seen = new Set<string>();
    catalog.achievements.forEach((ach, index) => {
      if (seen.has(ach.id))
        ctx.addIssue({ code: 'custom', path: ['achievements', index, 'id'], message: `Duplicate id ${ach.id}.` });
      seen.add(ach.id);
      if (typeof ach.cat === 'number' && ach.cat >= catalog.categories.length)
        ctx.addIssue({ code: 'custom', path: ['achievements', index, 'cat'], message: 'Unknown category index.' });
    });
  });

export type CatalogAchievement = z.infer<typeof CatalogAchievementSchema>;
export type AchievementCatalog = z.infer<typeof AchievementCatalogSchema>;

/** The category name of an achievement. */
export function achievementCategory(
  catalog: Pick<AchievementCatalog, 'categories'>,
  ach: Pick<CatalogAchievement, 'cat'>,
): string {
  return typeof ach.cat === 'number' ? (catalog.categories[ach.cat] ?? 'Other') : ach.cat;
}

/** Links the tree and the link index trust: game data or a hand review. */
export function isTrustedLink(ach: Pick<CatalogAchievement, 'conf'>): boolean {
  return ach.conf === 'data' || ach.conf === 'curated';
}

/**
 * The trusted achievements linked to a quest: all of them (any part) without
 * `partId`, or only that part's.
 */
export function linkedAchievementsForQuest(
  catalog: Pick<AchievementCatalog, 'achievements'> | readonly CatalogAchievement[],
  questId: string,
  partId?: string,
): CatalogAchievement[] {
  const list = 'achievements' in catalog ? catalog.achievements : catalog;
  return list.filter((ach) => isTrustedLink(ach) && ach.quest === questId && (partId == null || ach.part === partId));
}

/**
 * Whether the quest (or part) an achievement links to is done, from the
 * player's marks. A skipped quest earned nothing, so it never covers.
 */
export function achievementQuestCovered(
  ach: Pick<CatalogAchievement, 'quest' | 'part'>,
  gameId: string,
  marks: ReadonlyMap<string, QuestState>,
  line?: QuestLine,
): boolean {
  if (ach.quest == null) return false;
  if (marks.get(questMarkId(gameId, ach.quest)) === 'done') return true;
  if (ach.part != null) return marks.get(questMarkId(gameId, ach.quest, ach.part)) === 'done';
  if (!line || line.id !== ach.quest) return false;
  return (
    line.parts.length > 0 && line.parts.every((part) => marks.get(questMarkId(gameId, line.id, part.id)) === 'done')
  );
}

export interface EffectiveAchievementStatus {
  status: QuestState | null;
  /** Done because its quest is, computed at read time and never stored. */
  derived?: 'quest';
}

/**
 * Where an achievement stands: the player's own mark wins; otherwise an
 * `auto` achievement of a trusted link reads done while its quest is
 * (`questCovered`). Nothing derived is ever written, so devices cannot bounce.
 */
export function effectiveAchievementStatus(
  state: Pick<AppState, 'achievementLedgers'>,
  gameId: string,
  ach: Pick<CatalogAchievement, 'id' | 'grant' | 'conf'>,
  questCovered: boolean,
): EffectiveAchievementStatus {
  const own = achievementState(state, gameId, ach.id);
  if (own != null) return { status: own };
  if (ach.grant === 'auto' && isTrustedLink(ach) && questCovered) return { status: 'done', derived: 'quest' };
  return { status: null };
}

/**
 * One hand-reviewed Tier A missable (`app/src/data/achievements/tier-a.json`):
 * the achievement, the quest (or part) whose run can miss it, and a tip in
 * our own words. Merged into the catalog at build time as
 * `grant: 'action', conf: 'curated'`.
 */
export const TierACurationEntrySchema = z
  .object({
    id: z.string().regex(ACHIEVEMENT_ID_PATTERN),
    quest: z.string().regex(QUEST_ID_PATTERN),
    part: z.string().min(1).max(60).optional(),
    tip: text(200),
  })
  .strict();

export const TierAOverlaySchema = z
  .object({
    v: z.literal(1),
    games: z
      .object({
        genshin: z.array(TierACurationEntrySchema).max(2000),
        hsr: z.array(TierACurationEntrySchema).max(2000),
        zzz: z.array(TierACurationEntrySchema).max(2000),
        wuwa: z.array(TierACurationEntrySchema).max(2000),
      })
      .strict(),
  })
  .strict()
  .superRefine((overlay, ctx) => {
    for (const game of ACHIEVEMENT_GAMES) {
      const seen = new Set<string>();
      overlay.games[game].forEach((entry, index) => {
        if (seen.has(entry.id))
          ctx.addIssue({ code: 'custom', path: ['games', game, index, 'id'], message: `Duplicate id ${entry.id}.` });
        seen.add(entry.id);
      });
    }
  });

export type TierACurationEntry = z.infer<typeof TierACurationEntrySchema>;
export type TierAOverlay = z.infer<typeof TierAOverlaySchema>;

export interface TierAOverlayResult {
  achievements: CatalogAchievement[];
  /** Entries that cannot be merged, each a sentence naming the entry. */
  problems: string[];
}

/**
 * Merges a game's curated Tier A entries into its achievements. An entry is
 * refused when its achievement or quest (or part) does not exist, or when the
 * achievement's version is unknown or before `tierAFrom`: nothing outside the
 * hand-reviewed range is ever marked missable.
 */
export function applyTierAOverlay(
  game: AchievementGameKey,
  achievements: readonly CatalogAchievement[],
  entries: readonly TierACurationEntry[],
  quests: readonly { id: string; parts: readonly { id: string }[] }[],
  tierAFrom: string,
): TierAOverlayResult {
  const problems: string[] = [];
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const known = new Set(achievements.map((ach) => ach.id));
  const parts = new Map(quests.map((quest) => [quest.id, new Set(quest.parts.map((part) => part.id))]));
  for (const entry of entries) {
    const ref = `${entry.quest}${entry.part != null ? `|${entry.part}` : ''}`;
    if (!known.has(entry.id)) problems.push(`${game}: Tier A entry ${entry.id} is not in the catalog.`);
    const questParts = parts.get(entry.quest);
    if (!questParts || (entry.part != null && !questParts.has(entry.part)))
      problems.push(`${game}: Tier A entry ${entry.id} links to ${ref}, which the quest catalog lacks.`);
  }
  const merged = achievements.map((ach) => {
    const entry = byId.get(ach.id);
    if (!entry) return ach;
    if (ach.ver == null)
      problems.push(`${game}: Tier A entry ${ach.id} has no known version, so it cannot be placed from v${tierAFrom}.`);
    else if (!isTierACovered(ach.ver, tierAFrom))
      problems.push(`${game}: Tier A entry ${ach.id} is from v${ach.ver}, before the reviewed range v${tierAFrom}.`);
    const { id, title, cat, ver, reward, hidden, family } = ach;
    return {
      id,
      title,
      cat,
      ...(ver != null ? { ver } : {}),
      ...(reward != null ? { reward } : {}),
      ...(hidden ? { hidden } : {}),
      quest: entry.quest,
      ...(entry.part != null ? { part: entry.part } : {}),
      ...(family != null ? { family } : {}),
      grant: 'action' as const,
      conf: 'curated' as const,
      tip: entry.tip,
    };
  });
  return { achievements: merged, problems };
}
