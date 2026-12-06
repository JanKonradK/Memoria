// Prints the size and performance baseline the simplification plan measures
// against (docs/unified-qol-tree-plan.md, section 4). No dependencies.
//
//   node scripts/measure-baseline.mjs          Markdown summary
//   node scripts/measure-baseline.mjs --json   the same numbers as JSON
//
// Build first (npm run build) to include app/dist chunk sizes.
import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { gzipSync } from 'node:zlib';
import { fileURLToPath } from 'node:url';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const appSrc = path.join(root, 'app/src');
const rel = (file) => path.relative(root, file).split(path.sep).join('/');

function walk(dir) {
  if (!existsSync(dir)) return [];
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return entry.name === 'node_modules' ? [] : walk(full);
    return [full];
  });
}

const lines = (text) => (text.length ? text.split('\n').length - (text.endsWith('\n') ? 1 : 0) : 0);
const read = (file) => readFileSync(file, 'utf8');

function tally(files) {
  let lineCount = 0;
  let bytes = 0;
  for (const file of files) {
    const text = read(file);
    lineCount += lines(text);
    bytes += Buffer.byteLength(text);
  }
  return { files: files.length, lines: lineCount, bytes };
}

const sources = walk(appSrc);
const isTest = (file) => /\.test\.(?:[jt]sx?|mjs)$/.test(file);
const css = sources.filter((file) => file.endsWith('.css'));
const tsx = sources.filter((file) => file.endsWith('.tsx') && !isTest(file));
const ts = sources.filter((file) => file.endsWith('.ts') && !file.endsWith('.d.ts') && !isTest(file));
// Tests live beside the workspaces, not in app/src.
const tests = ['app/test', 'shared/test', 'desktop/test'].flatMap((dir) => walk(path.join(root, dir))).filter(isTest);

// The look and theme system: every look, its pickers, and the identity layers on top.
const lookPattern =
  /^app\/src\/(looks\/|looks\.ts$|fonts\.ts$|icon-sets\.ts$|nav-icons\.tsx$|splash\.ts$|game-logo[^/]*$|components\/GameLogo\.tsx$|components\/settings\/(LookPicker|PaletteSettings|IconPicker|MarkPicker)\.tsx$|components\/settings\/looks-settings\.css$)/;
const lookFiles = sources.filter((file) => lookPattern.test(rel(file)));

// Declarations, not mentions in comments: `backdrop-filter:` and its -webkit- twin.
let backdropFilters = 0;
let webkitBackdropFilters = 0;
const backdropFiles = {};
for (const file of [...css, ...tsx]) {
  const text = read(file).replace(/\/\*[\s\S]*?\*\//g, '');
  const plain = (text.match(/(?<![-\w])backdrop-filter\s*:/g) ?? []).length;
  const webkit = (text.match(/-webkit-backdrop-filter\s*:/g) ?? []).length;
  backdropFilters += plain;
  webkitBackdropFilters += webkit;
  if (plain) backdropFiles[rel(file)] = plain;
}

// Static `import '@fontsource/…'` statements load with the app; dynamic import() does not.
let eagerFontsource = 0;
const fontFiles = {};
for (const file of [...tsx, ...ts]) {
  const count = (read(file).match(/^\s*import\s+['"]@fontsource\//gm) ?? []).length;
  if (count) {
    eagerFontsource += count;
    fontFiles[rel(file)] = count;
  }
}

const storeFile = path.join(appSrc, 'store.ts');
const storeLines = existsSync(storeFile) ? lines(read(storeFile)) : null;

// Feed times are server wall-clock; read as UTC they are within half a day, fine for live/expired counts.
const feedFile = path.join(appSrc, 'data/feed/current.json');
const feedText = read(feedFile);
const feed = JSON.parse(feedText);
const now = Date.now();
const endOf = (event) => Date.parse(`${event.end.replace(' ', 'T')}Z`);
const events = feed.events ?? [];
const live = events.filter((event) => endOf(event) >= now).length;
const byGame = {};
for (const event of events) {
  const row = (byGame[event.game] ??= { live: 0, expired: 0 });
  row[endOf(event) >= now ? 'live' : 'expired'] += 1;
}

const distDir = path.join(root, 'app/dist');
let dist = null;
if (existsSync(distDir)) {
  const chunks = walk(distDir)
    .filter((file) => /\.(js|css)$/.test(file))
    .map((file) => {
      const data = readFileSync(file);
      return { file: rel(file), bytes: statSync(file).size, gzip: gzipSync(data).length };
    })
    .sort((a, b) => b.bytes - a.bytes);
  const sum = (kind, key) =>
    chunks.filter((chunk) => chunk.file.endsWith(kind)).reduce((total, chunk) => total + chunk[key], 0);
  // What the first paint waits for: the entry script and every chunk index.html preloads.
  const indexHtml = path.join(distDir, 'index.html');
  const initialFiles = existsSync(indexHtml)
    ? [...read(indexHtml).matchAll(/(?:src|href)="\/?([^"]+\.(?:js|css))"/g)].map((match) => `app/dist/${match[1]}`)
    : [];
  const initial = chunks.filter((chunk) => initialFiles.includes(chunk.file));
  dist = {
    initial: {
      files: initial.length,
      bytes: initial.reduce((total, chunk) => total + chunk.bytes, 0),
      gzip: initial.reduce((total, chunk) => total + chunk.gzip, 0),
    },
    js: { bytes: sum('.js', 'bytes'), gzip: sum('.js', 'gzip') },
    css: { bytes: sum('.css', 'bytes'), gzip: sum('.css', 'gzip') },
    largest: chunks.slice(0, 10),
  };
}

const result = {
  measuredAt: new Date(now).toISOString(),
  css: tally(css),
  tsx: tally(tsx),
  ts: tally(ts),
  tests: tally(tests),
  lookTheme: { ...tally(lookFiles), paths: lookFiles.map(rel).sort() },
  storeTsLines: storeLines,
  feed: {
    bytes: Buffer.byteLength(feedText),
    events: events.length,
    live,
    expired: events.length - live,
    codes: (feed.codes ?? []).length,
    byGame,
  },
  backdropFilter: { declarations: backdropFilters, webkit: webkitBackdropFilters, byFile: backdropFiles },
  eagerFontsource: { imports: eagerFontsource, byFile: fontFiles },
  dist,
};

if (process.argv.includes('--json')) {
  console.log(JSON.stringify(result, null, 2));
} else {
  const kb = (bytes) => `${(bytes / 1024).toFixed(1)} KB`;
  const row = (label, t) => `| ${label} | ${t.files} | ${t.lines.toLocaleString('en')} | ${kb(t.bytes)} |`;
  const out = [
    `# Memoria baseline — ${result.measuredAt}`,
    '',
    '| Code | Files | Lines | Size |',
    '|---|---:|---:|---:|',
    row('CSS', result.css),
    row('TSX (no tests)', result.tsx),
    row('TS (no tests)', result.ts),
    row('Tests (app, shared, desktop)', result.tests),
    row('Look & theme system', result.lookTheme),
    `| \`store.ts\` | 1 | ${storeLines?.toLocaleString('en') ?? '—'} | |`,
    '',
    '| Runtime cost | Value |',
    '|---|---|',
    `| \`current.json\` | ${kb(result.feed.bytes)} · ${result.feed.events} events (${result.feed.live} live, ${result.feed.expired} ended) · ${result.feed.codes} codes |`,
    `| \`backdrop-filter\` declarations | ${backdropFilters} (+${webkitBackdropFilters} -webkit-) |`,
    `| Eager \`@fontsource\` imports | ${eagerFontsource} |`,
    ...(dist
      ? [
          `| Initial load (entry + preloads) | ${dist.initial.files} files · ${kb(dist.initial.bytes)} (${kb(dist.initial.gzip)} gz) |`,
          `| All \`app/dist\` JS / CSS | ${kb(dist.js.bytes)} (${kb(dist.js.gzip)} gz) / ${kb(dist.css.bytes)} (${kb(dist.css.gzip)} gz) |`,
        ]
      : ['| `app/dist` | not built — run `npm run build` |']),
    '',
    '| Feed by game | Live | Ended |',
    '|---|---:|---:|',
    ...Object.entries(byGame)
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([game, counts]) => `| ${game} | ${counts.live} | ${counts.expired} |`),
  ];
  if (dist) {
    out.push('', '| Largest chunks | Size | Gzip |', '|---|---:|---:|');
    for (const chunk of dist.largest) out.push(`| \`${chunk.file}\` | ${kb(chunk.bytes)} | ${kb(chunk.gzip)} |`);
  }
  console.log(out.join('\n'));
}
