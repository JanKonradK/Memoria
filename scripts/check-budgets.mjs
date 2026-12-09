// The Stage 3 size budgets (docs/unified-qol-tree-plan.md, section 4), checked
// offline from the sources, no build needed. Each budget only moves with a
// decision in review, never to make a failing change pass.
//
//   node scripts/check-budgets.mjs
//
// Prints one row per budget and exits 1 with what to do when any is breached.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const GAMES = ['genshin', 'hsr', 'zzz', 'wuwa'];
const read = (file) => readFileSync(path.join(root, file), 'utf8');
const lines = (text) => (text.length ? text.split('\n').length - (text.endsWith('\n') ? 1 : 0) : 0);
const kb = (bytes) => `${(bytes / 1024).toFixed(1)} KB`;
const withoutComments = (css) => css.replace(/\/\*[\s\S]*?\*\//g, '');

function walk(dir) {
  const full = path.join(root, dir);
  if (!existsSync(full)) return [];
  return readdirSync(full, { withFileTypes: true }).flatMap((entry) => {
    const child = `${dir}/${entry.name}`;
    return entry.isDirectory() ? walk(child) : [child];
  });
}

/** Runs a repo script's offline --check; its own messages say what is stale or invalid. */
function runCheck(script) {
  const result = spawnSync(process.execPath, [path.join(root, script), '--check'], { cwd: root, encoding: 'utf8' });
  return { ok: result.status === 0, output: `${result.stdout ?? ''}${result.stderr ?? ''}`.trim() };
}

const rows = [];
/** One budget: `value` against `limit`, with the fix to print when it is over. */
function budget(name, value, limit, format, fix) {
  rows.push({ name, value, limit, format, fix, ok: value <= limit });
}

// ── Lazy data: link indexes and achievement catalogs ───────────────────────

const linkCheck = runCheck('scripts/build-link-index.mjs');
const catalogCheck = runCheck('scripts/build-achievement-catalogs.mjs');
for (const game of GAMES) {
  const file = `app/src/data/links/${game}.json`;
  budget(
    `Link index ${game} (gzip)`,
    existsSync(path.join(root, file)) ? gzipSync(read(file)).length : Infinity,
    5 * 1024,
    kb,
    `Shrink ${file}: it loads with the app. Rebuild with node scripts/build-link-index.mjs.`,
  );
}
for (const game of GAMES) {
  const file = `app/src/data/achievements/${game}.json`;
  budget(
    `Achievements ${game} (raw)`,
    existsSync(path.join(root, file)) ? Buffer.byteLength(read(file)) : Infinity,
    400 * 1024,
    kb,
    `Trim ${file}: facts only, one chunk per game.`,
  );
}

// ── Feed, fonts, blur and the look system ──────────────────────────────────

const feedFile = 'app/src/data/feed/current.json';
budget(
  '`current.json` (raw)',
  Buffer.byteLength(read(feedFile)),
  95 * 1024,
  kb,
  `Archive ended events from ${feedFile} with npm run feed:archive.`,
);

// Static `import '@fontsource/…'` / `@import '@fontsource/…'` load with the app; import() does not.
const fontEntries = ['app/src/main.tsx', 'app/src/index.css'];
const eagerFonts = fontEntries.reduce(
  (sum, file) => sum + (read(file).match(/^\s*@?import\s+(?:url\()?['"]@fontsource(?:-variable)?\//gm) ?? []).length,
  0,
);
budget(
  'Eager `@fontsource` imports',
  eagerFonts,
  4,
  String,
  `Load the new face lazily (app/src/fonts.ts) instead of importing it in ${fontEntries.join(' or ')}.`,
);

// Declarations, not mentions in comments; the -webkit- twin is not counted.
const cssFiles = walk('app/src').filter((file) => file.endsWith('.css'));
const blurs = cssFiles.reduce(
  (sum, file) => sum + (withoutComments(read(file)).match(/(?<![-\w])backdrop-filter\s*:/g) ?? []).length,
  0,
);
budget(
  '`backdrop-filter` declarations',
  blurs,
  16,
  String,
  'Blur only fixed, non-scrolling chrome (the dock, open sheets); give scrolling surfaces an opaque ground.',
);

const lookFiles = [...walk('app/src/looks').filter((file) => file.endsWith('.css')), 'app/src/palettes.ts'];
budget(
  'Look CSS + `palettes.ts` lines',
  lookFiles.reduce((sum, file) => sum + lines(read(file)), 0),
  1850,
  (value) => value.toLocaleString('en'),
  'Move repeated look rules onto shared tokens and primitives (app/src/looks/looks.css) before adding more.',
);

// ── Report ─────────────────────────────────────────────────────────────────

const checks = [
  ['`build-link-index.mjs --check`', linkCheck, 'Run node scripts/build-link-index.mjs and commit the result.'],
  [
    '`build-achievement-catalogs.mjs --check`',
    catalogCheck,
    'Fix app/src/data/achievements/tier-a.json or rebuild with node scripts/build-achievement-catalogs.mjs.',
  ],
];

const table = [
  '| Budget | Value | Limit | |',
  '|---|---:|---:|---|',
  ...rows.map(
    (row) =>
      `| ${row.name} | ${Number.isFinite(row.value) ? row.format(row.value) : 'missing'} | ${row.format(row.limit)} | ${row.ok ? 'ok' : 'OVER'} |`,
  ),
  ...checks.map(
    ([name, result]) => `| ${name} | ${result.ok ? 'valid' : 'failed'} | valid | ${result.ok ? 'ok' : 'FAIL'} |`,
  ),
];
console.log(table.join('\n'));

const problems = [
  ...rows
    .filter((row) => !row.ok)
    .map(
      (row) =>
        `${row.name}: ${Number.isFinite(row.value) ? row.format(row.value) : 'missing'}, over the ${row.format(row.limit)} budget. ${row.fix}`,
    ),
  ...checks.filter(([, result]) => !result.ok).map(([name, result, fix]) => `${name} failed. ${fix}\n${result.output}`),
];
if (problems.length) {
  console.error(`\n${problems.length} budget${problems.length === 1 ? '' : 's'} breached:`);
  for (const problem of problems) console.error(`- ${problem}`);
  process.exit(1);
}
console.log(`\nAll ${rows.length + checks.length} budgets hold.`);
