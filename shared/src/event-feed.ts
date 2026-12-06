import { z } from 'zod';
import { DateTime } from 'luxon';
import { QUEST_ID_PATTERN } from './quests';
import type { BannerKind, EventType } from './types';

export const MAX_EVENT_FEED_BYTES = 512 * 1024;

export interface PublicFeedEvent {
  bannerKind?: BannerKind;
  category?: 'teyvat' | 'miliastra';
  game: string;
  name: string;
  type: EventType;
  start: string;
  end: string;
  dateOnly?: boolean;
  timezone?: string;
  startTimezone?: string;
  endTimezone?: string;
  dailyTouch?: boolean;
  /** Premium currency the event pays in total, as the notice states it. */
  reward?: number;
  notify?: boolean;
  notes?: string;
  sourceKey: string;
  /**
   * Tree links (feed v2, optional; older apps strip them). None of these is
   * copied onto GameEvent rows or into the seed fingerprint.
   */
  /** sourceKey of the main event, in the same game, this one belongs under. */
  parent?: string;
  /** Recurring family across patches, `<game>:<slug>`; achievements link here, never to a sourceKey. */
  family?: string;
  /** The patch's main event. At most a convention of one per game per patch; never has a parent. */
  flagship?: true;
  /** A bonus or modifier with nothing to tick (double drops): shown as info, never as a to-do. */
  passive?: true;
  /** The catalog quest, or one part of it, this event rewards (an Archon Quest timed reward). */
  quest?: { id: string; part?: string };
}

const serverTime = z
  .string()
  .regex(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}(?::\d{2})?$/)
  .refine(
    (value) =>
      DateTime.fromFormat(value, value.length === 19 ? 'yyyy-MM-dd HH:mm:ss' : 'yyyy-MM-dd HH:mm', { zone: 'UTC' })
        .isValid,
    'The calendar date is invalid.',
  );
const timezone = z
  .string()
  .min(1)
  .max(100)
  .refine((zone) => DateTime.now().setZone(zone).isValid, 'The calendar timezone is invalid.');
export const PublicFeedEventSchema = z.object({
  game: z.string().min(1).max(20),
  name: z.string().min(1).max(500),
  type: z.enum(['banner', 'event', 'cycle', 'maintenance', 'livestream', 'custom']),
  category: z.enum(['teyvat', 'miliastra']).optional(),
  bannerKind: z.enum(['character', 'weapon', 'support', 'memory', 'other']).optional(),
  start: serverTime,
  end: serverTime,
  dateOnly: z.boolean().optional(),
  timezone: timezone.optional(),
  startTimezone: timezone.optional(),
  endTimezone: timezone.optional(),
  dailyTouch: z.boolean().optional(),
  reward: z.number().int().min(1).max(1_000_000).optional(),
  notify: z.boolean().optional(),
  notes: z.string().max(20_000).optional(),
  sourceKey: z.string().min(1).max(300),
  parent: z.string().min(1).max(300).optional(),
  family: z
    .string()
    .regex(/^[a-z0-9]+:[a-z0-9-]{1,80}$/)
    .optional(),
  flagship: z.literal(true).optional(),
  passive: z.literal(true).optional(),
  quest: z
    .object({
      id: z.string().regex(QUEST_ID_PATTERN).max(120),
      part: z.string().min(1).max(60).optional(),
    })
    .optional(),
});

/** Most entries a feed's `renamed` map may carry; old keys are pruned after about two patches. */
export const MAX_FEED_RENAMES = 500;

type FeedIssue = { message: string; path: (string | number)[] };

/**
 * The tree invariants of a feed: parents resolve in the same game without
 * loops, flagships are roots, passive bonuses are leaves without a reward,
 * and a rename points at a key that is not itself renamed.
 */
export function feedTreeIssues(feed: {
  events: readonly Pick<PublicFeedEvent, 'game' | 'sourceKey' | 'parent' | 'flagship' | 'passive' | 'reward'>[];
  renamed?: Readonly<Record<string, string>>;
}): FeedIssue[] {
  const issues: FeedIssue[] = [];
  const byKey = new Map(feed.events.map((event) => [`${event.game}:${event.sourceKey}`, event]));
  feed.events.forEach((event, index) => {
    const path = ['events', index];
    if (event.passive && event.reward != null)
      issues.push({ path: [...path, 'reward'], message: 'A passive event cannot carry a reward to claim.' });
    if (event.parent == null) return;
    if (event.parent === event.sourceKey) {
      issues.push({ path: [...path, 'parent'], message: 'An event cannot be its own parent.' });
      return;
    }
    if (event.flagship) issues.push({ path: [...path, 'parent'], message: 'A flagship event cannot have a parent.' });
    const parent = byKey.get(`${event.game}:${event.parent}`);
    if (!parent) {
      issues.push({ path: [...path, 'parent'], message: 'The parent is not an event of the same game.' });
      return;
    }
    if (parent.passive) issues.push({ path: [...path, 'parent'], message: 'A passive event cannot be a parent.' });
    // Walk up; a chain longer than the feed itself can only be a loop.
    const seen = new Set([event.sourceKey]);
    for (let step: typeof parent | undefined = parent; step?.parent != null;) {
      if (seen.has(step.sourceKey)) {
        issues.push({ path: [...path, 'parent'], message: 'Event parents form a loop.' });
        break;
      }
      seen.add(step.sourceKey);
      step = byKey.get(`${event.game}:${step.parent}`);
    }
  });
  for (const [from, to] of Object.entries(feed.renamed ?? {})) {
    if (from === to) issues.push({ path: ['renamed', from], message: 'A rename must change the key.' });
    else if (Object.hasOwn(feed.renamed ?? {}, to))
      issues.push({ path: ['renamed', from], message: 'Renames cannot chain; point the old key at the final one.' });
  }
  return issues;
}

/**
 * A reward code in the signed feed. Livestream codes last about a day, so they
 * travel with the calendar instead of waiting for an app release.
 */
export const FeedCodeSchema = z.object({
  /** Preset key of the game. */
  game: z.string().min(1).max(20),
  code: z.string().regex(/^[A-Za-z0-9]{3,40}$/),
  rewards: z.string().max(300),
  /** When the code stops working, as an ISO date-time with its offset. Absent: unknown. */
  expiresAt: z.iso.datetime({ offset: true }).optional(),
  redeemUrl: z
    .string()
    .url()
    .max(500)
    .refine((url) => url.startsWith('https://'), 'Redeem links must use https.')
    .optional(),
});
export type FeedCode = z.infer<typeof FeedCodeSchema>;

export const RemoteEventFeedSchema = z
  .object({
    version: z.literal(2),
    generatedAt: z.iso.datetime({ offset: true }),
    seedUpdated: z.string().regex(/^\d{4}-\d{2}-\d{2}$/),
    revision: z.string().min(1).max(80),
    events: z.array(PublicFeedEventSchema).max(3000),
    codes: z.array(FeedCodeSchema).max(200).optional(),
    withdrawn: z.array(z.string().min(1).max(300)).max(1000),
    /** Old sourceKey → new one for the same event (a seed row replaced by its notice). Applied at read time. */
    renamed: z
      .record(z.string().min(1).max(300), z.string().min(1).max(300))
      .refine((map) => Object.keys(map).length <= MAX_FEED_RENAMES, 'The calendar feed has too many renames.')
      .optional(),
  })
  .superRefine((feed, context) => {
    const seen = new Set<string>();
    for (const event of feed.events) {
      const key = `${event.game}:${event.sourceKey}`;
      if (seen.has(key))
        context.addIssue({ code: 'custom', message: 'The calendar feed has duplicate event identities.' });
      seen.add(key);
    }
    for (const issue of feedTreeIssues(feed)) context.addIssue({ code: 'custom', ...issue });
  });

export type RemoteEventFeed = z.infer<typeof RemoteEventFeedSchema>;

export interface RemoteEventImportResult {
  applied: number;
  skipped: boolean;
  error?: string;
}
