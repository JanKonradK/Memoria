// Builds app/src/data/links/<game>.json: the small always-loaded index that
// links feed events to catalog quests and counts each quest's linked
// achievements (shared/src/link-index.ts), from app/src/data/achievements/<game>.json
// when the game has one.
//
//   node scripts/build-link-index.mjs           write the files
//   node scripts/build-link-index.mjs --check   fail when a file is stale or invalid
//
// Run after `npm run export:events`: the index records the feed revision.
import { build } from 'esbuild';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import path from 'node:path';

const GAMES = ['genshin', 'hsr', 'zzz', 'wuwa'];
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const bundled = await build({
  stdin: {
    contents:
      "export { buildLinkIndex, LinkIndexSchema, QuestCatalogSchema, AchievementCatalogSchema, TIER_A_FROM } from './shared/src/index.ts'; export { SEED_EVENTS } from './app/src/data/seed-feed.ts';",
    resolveDir: root,
  },
  bundle: true,
  platform: 'node',
  format: 'esm',
  write: false,
});
const { buildLinkIndex, LinkIndexSchema, QuestCatalogSchema, AchievementCatalogSchema, TIER_A_FROM, SEED_EVENTS } =
  await import(`data:text/javascript;base64,${Buffer.from(bundled.outputFiles[0].text).toString('base64')}`);

const check = process.argv.includes('--check');
const published = JSON.parse(await readFile(path.join(root, 'app/public/events.json'), 'utf8'));
// The signed envelope's payload is base64 of { context, sequence, data }; export --check verifies the signature.
const { revision } = JSON.parse(Buffer.from(published.payload, 'base64').toString('utf8')).data;
const outDir = path.join(root, 'app/src/data/links');
await mkdir(outDir, { recursive: true });

let failed = false;
for (const game of GAMES) {
  const catalog = QuestCatalogSchema.parse(
    JSON.parse(await readFile(path.join(root, `app/src/data/quests/${game}.json`), 'utf8')),
  );
  const achievementsFile = await readFile(path.join(root, `app/src/data/achievements/${game}.json`), 'utf8').catch(
    () => null,
  );
  const achievements = achievementsFile
    ? AchievementCatalogSchema.parse(JSON.parse(achievementsFile)).achievements
    : undefined;
  const { index, missing } = buildLinkIndex(game, revision, SEED_EVENTS, catalog.quests, {
    achievements,
    tierAFrom: TIER_A_FROM[game],
  });
  if (missing.length) {
    console.error(
      `${game}: feed events or achievements link to quests or parts the catalog lacks: ${missing.join(', ')}`,
    );
    failed = true;
  }
  const json = `${JSON.stringify(LinkIndexSchema.parse(index))}\n`;
  const file = path.join(outDir, `${game}.json`);
  const size = `${Buffer.byteLength(json)} B, ${gzipSync(json).length} B gzip`;
  if (check) {
    const onDisk = await readFile(file, 'utf8').catch(() => null);
    if (onDisk !== json) {
      console.error(`${path.relative(root, file)} is stale. Run node scripts/build-link-index.mjs.`);
      failed = true;
    } else console.log(`${game}: link index current (${size}).`);
  } else {
    await writeFile(file, json);
    console.log(
      `${game}: ${Object.keys(index.e).length} event links, ${Object.keys(index.q).length} quests with achievements (${size}).`,
    );
  }
}
if (failed) process.exit(1);
