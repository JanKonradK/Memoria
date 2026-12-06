import type { PublicFeedEvent } from '@memoria/shared';
import { SEED_EVENTS, type SeedBundle } from '../../src/data/seed-events';
import beforeArchive from './seed-bundle-before-archive.json' with { type: 'json' };

/**
 * The bundle as it stood before ended events moved to the version archive, so
 * regression specs can keep replaying the October–November facts they were
 * written against. Every event is read back from current.json or the archive,
 * unchanged.
 */
const archived = import.meta.glob<PublicFeedEvent[]>('../../src/data/feed/archive/*.json', {
  eager: true,
  import: 'default',
});
const byKey = new Map(
  [...Object.values(archived).flat(), ...SEED_EVENTS].map((event) => [`${event.game}|${event.sourceKey}`, event]),
);

export const HISTORICAL_SEED_BUNDLE: SeedBundle = {
  events: beforeArchive.keys.map((key) => byKey.get(key)!),
  updated: beforeArchive.updated,
  withdrawn: beforeArchive.withdrawn,
};
