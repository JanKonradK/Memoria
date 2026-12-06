// Builds app/src/data/achievements/<game>.json: the lazy, facts-only
// achievement catalogs of Genshin, HSR, ZZZ and WuWa
// (shared/src/achievement-catalog.ts).
//
//   node scripts/build-achievement-catalogs.mjs            fetch the sources, write the files
//   node scripts/build-achievement-catalogs.mjs --check    validate the bundled files (offline)
//   --game <key>    one game only
//   --cache <dir>   where downloads are kept (default: <os tmp>/memoria-achievement-sources)
//
// Tier A missables are curated by hand in app/src/data/achievements/tier-a.json
// (shared TierAOverlaySchema) and merged in as `grant: 'action', conf: 'curated'`
// with an own-words tip. Both the build and --check refuse an entry whose
// achievement, quest or part is missing, or whose version is unknown or before
// the game's tierAFrom; --check also fails when a catalog lacks its merged entries.
//
// Facts only: the game's own id, title, category, version and reward, read from
// open datamined tables. Descriptions are read to find quest links and are never
// written out. Each source is pinned to the commit it was read at (`source`).
// Set GITHUB_TOKEN to lift GitHub's anonymous rate limit.
//
// Quest links (`conf: 'data'`, `grant: 'auto'`) come from one rule only: the
// achievement's whole condition text is "Complete <qualifier> "<title>"" and
// <title> equals exactly one catalog quest (or part) title, compared without
// case or punctuation. Anything looser is left unlinked rather than guessed.
import { build } from 'esbuild';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';
import path from 'node:path';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const bundled = await build({
  stdin: {
    contents:
      "export { AchievementCatalogSchema, QuestCatalogSchema, TierAOverlaySchema, applyTierAOverlay, TIER_A_FROM, ACHIEVEMENT_GAMES, compareVersions } from './shared/src/index.ts';",
    resolveDir: root,
  },
  bundle: true,
  platform: 'node',
  format: 'esm',
  write: false,
});
const {
  AchievementCatalogSchema,
  QuestCatalogSchema,
  TierAOverlaySchema,
  applyTierAOverlay,
  TIER_A_FROM,
  ACHIEVEMENT_GAMES,
  compareVersions,
} = await import(`data:text/javascript;base64,${Buffer.from(bundled.outputFiles[0].text).toString('base64')}`);

const args = process.argv.slice(2);
const flag = (name) => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const check = args.includes('--check');
const only = flag('--game');
const cacheDir = path.resolve(flag('--cache') ?? path.join(tmpdir(), 'memoria-achievement-sources'));
const games = only ? [only] : ACHIEVEMENT_GAMES;
if (only && !ACHIEVEMENT_GAMES.includes(only)) throw new Error(`--game takes ${ACHIEVEMENT_GAMES.join(', ')}.`);
const outDir = path.join(root, 'app/src/data/achievements');
const tierAFile = path.join(outDir, 'tier-a.json');
/** Each file stays far below scripts/check-pwa.mjs's 512 KB chunk backstop. */
const RAW_BUDGET = 400 * 1024;

// ── Fetching ───────────────────────────────────────────────────────────────

const headers = {
  'User-Agent': 'memoria-achievement-catalogs',
  ...(process.env.GITHUB_TOKEN ? { Authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {}),
};

async function githubJson(url) {
  const response = await fetch(url, { headers: { ...headers, Accept: 'application/vnd.github+json' } });
  if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
  return response.json();
}

const shas = new Map();
async function commitOf(repo, ref) {
  const key = `${repo}@${ref}`;
  if (!shas.has(key)) shas.set(key, (await githubJson(`https://api.github.com/repos/${repo}/commits/${ref}`)).sha);
  return shas.get(key);
}

/** A file of `repo` at a commit, from the cache when it was fetched before. */
async function raw(repo, sha, file) {
  const local = path.join(cacheDir, repo.replace('/', '__'), sha, file);
  if (!existsSync(local)) {
    const url = `https://raw.githubusercontent.com/${repo}/${sha}/${file}`;
    const response = await fetch(url, { headers });
    if (!response.ok) throw new Error(`${url}: HTTP ${response.status}`);
    await mkdir(path.dirname(local), { recursive: true });
    await writeFile(local, Buffer.from(await response.arrayBuffer()));
  }
  return JSON.parse((await readFile(local, 'utf8')).replace(/^\uFEFF/, ''));
}

async function source(repo, ref, files) {
  const sha = await commitOf(repo, ref);
  const data = await Promise.all(files.map((file) => raw(repo, sha, file)));
  return { data, label: `${repo}@${sha.slice(0, 12)}` };
}

// ── Cleaning and linking ───────────────────────────────────────────────────

/** A title as the game shows it: markup out, a gendered pair as "his / hers". */
function cleanTitle(title, game) {
  const text = String(title ?? '')
    .replace(/\{M#([^}]*)\}\{F#([^}]*)\}/g, '$1 / $2')
    .replace(/\{F#([^}]*)\}\{M#([^}]*)\}/g, '$2 / $1')
    .replace(/\{NICKNAME\}/g, 'Trailblazer')
    .replace(/<[^>]+>/g, '')
    .replace(/\s+/g, ' ')
    .trim();
  if (/[{}]/.test(text)) throw new Error(`${game}: a title keeps a placeholder this script does not know: ${text}`);
  return text;
}

const fold = (value) =>
  String(value)
    .normalize('NFKC')
    .toLowerCase()
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();
const COMPLETE = /^Complete (?:the )?(?:quest |[A-Z][^"“”「」]{0,60}? )?["“「]([^"“”「」]+)["”」]\.?$/;

function questLinker(quests) {
  const byTitle = new Map();
  const add = (key, ref) => byTitle.set(key, [...(byTitle.get(key) ?? []), ref]);
  for (const quest of quests) add(`q:${fold(quest.title)}`, { quest: quest.id });
  for (const quest of quests)
    for (const part of quest.parts) add(`p:${fold(part.title)}`, { quest: quest.id, part: part.id });
  return (description) => {
    const match = COMPLETE.exec(
      String(description ?? '')
        .replace(/<[^>]+>/g, '')
        .trim(),
    );
    if (!match) return null;
    const title = fold(match[1]);
    const quest = byTitle.get(`q:${title}`) ?? [];
    if (quest.length === 1) return quest[0];
    if (quest.length > 1) return null;
    const part = byTitle.get(`p:${title}`) ?? [];
    return part.length === 1 ? part[0] : null;
  };
}

// ── Per-game readers: [{ id, title, cat (name), ver, reward?, hidden?, desc }] ──

async function readGenshin() {
  const {
    data: [catalog],
    label,
  } = await source('MadeBaruna/paimon-moe', 'main', ['src/data/achievement/en.json']);
  const rows = [];
  for (const category of Object.values(catalog)) {
    for (const item of category.achievements.flat()) {
      rows.push({
        id: String(item.id),
        title: item.name,
        cat: category.name,
        ver: item.ver ?? null,
        reward: item.reward,
        desc: item.desc,
      });
    }
  }
  return { rows, source: `${label} src/data/achievement/en.json`, skipped: [] };
}

async function readHsr() {
  const [bowja, starRailRes] = await Promise.all([
    source('theBowja/starrail-data', 'main', ['data/EN/achievements.json']),
    source('Mar-7th/StarRailRes', 'master', ['index_new/en/achievements.json']),
  ]);
  const hidden = new Map(Object.values(starRailRes.data[0]).map((item) => [String(item.id), item.hide === true]));
  const reward = { High: 20, Mid: 10, Low: 5 };
  const items = Object.values(bowja.data[0]).sort((a, b) => a.SeriesId - b.SeriesId || a.SortOrder - b.SortOrder);
  const rows = items.map((item) => ({
    id: String(item.Id),
    title: item.Name,
    cat: item.SeriesText,
    ver: item.VersionAdded ?? null,
    ...(reward[item.Rarity] ? { reward: reward[item.Rarity] } : {}),
    ...(hidden.get(String(item.Id)) ? { hidden: true } : {}),
    desc: item.Description,
  }));
  const ids = new Set(rows.map((row) => row.id));
  const notInBowja = [...hidden.keys()].filter((id) => !ids.has(id));
  return {
    rows,
    source: `${bowja.label} data/EN/achievements.json (titles, series, versions, rarity); ${starRailRes.label} index_new/en/achievements.json (hidden)`,
    skipped: notInBowja.map((id) => `${id} (in StarRailRes only)`),
  };
}

async function readZzz() {
  const repo = 'malu-no996/ZenlessData';
  const tableFile = 'FileCfg/AchievementTemplateTb.json';
  const tables = await source(repo, 'master', [
    tableFile,
    'FileCfg/AchieveSecondClassConfigTemplateTb.json',
    'TextMap/TextMap_ENTemplateTb.json',
  ]);
  const [achievements, classes, text] = tables.data;
  const list = (table) => Object.values(table)[0];
  // The tables' field names are obfuscated and change every build; these are read
  // off the values (id, text keys, class id, sort key, reward tier 1/2/3) at the
  // pinned commit, and a build that renames them fails here instead of guessing.
  const FIELDS = ['JGKGGKEGMJO', 'CIOOLEGLFAF', 'BDEAIGIJDEE', 'BLLGHMGFLAD', 'MCALIALDGFI', 'EOKBNPEOIGJ'];
  const missing = FIELDS.filter((field) => !(field in (list(achievements)[0] ?? {})));
  if (missing.length)
    throw new Error(`zzz: ${tableFile} no longer has ${missing.join(', ')}; re-read the field names.`);
  const classOf = new Map(
    list(classes)
      .map((row) => ({
        id: row.DBAMKKGGNIG,
        name: text[row.OPIGNFKOCNH],
        group: row.CABJHPDAEFA,
        sort: row.AMFKKBMPLEO,
      }))
      .sort((a, b) => a.group - b.group || a.sort - b.sort || a.id - b.id)
      .map((row, order) => [row.id, { ...row, order }]),
  );
  // The version an achievement arrived in: the first build of the table's own
  // history (commits named "OSPRODWin<version>…") that has it. The history starts
  // mid-1.1, so ids already in its first build stay without a version.
  const pinned = await commitOf(repo, 'master');
  const history = [];
  for (let page = 1; ; page++) {
    const batch = await githubJson(
      `https://api.github.com/repos/${repo}/commits?path=${tableFile}&sha=${pinned}&per_page=100&page=${page}`,
    );
    history.push(...batch);
    if (batch.length < 100) break;
  }
  const builds = history
    .map((commit) => ({
      sha: commit.sha,
      date: commit.commit.committer.date,
      version: /^(?:OS|CN)PRODWin(\d+\.\d+)\.\d+_/.exec(commit.commit.message)?.[1],
    }))
    .filter((build) => build.version)
    .sort((a, b) => compareVersions(a.version, b.version) || (a.date < b.date ? -1 : a.date > b.date ? 1 : 0));
  const firstSeen = new Map();
  for (const [index, build] of builds.entries()) {
    // A build whose table is not a list (one was committed broken and reverted) says nothing.
    const table = list(await raw(repo, build.sha, tableFile));
    if (!Array.isArray(table)) continue;
    for (const row of table) {
      const name = Object.values(row).find((value) => typeof value === 'string' && /^AchievementName_\d+$/.test(value));
      const id = name?.slice('AchievementName_'.length);
      if (id && !firstSeen.has(id)) firstSeen.set(id, index === 0 ? null : build.version);
    }
  }
  const rewardTier = { 1: 5, 2: 10, 3: 20 };
  const rows = [];
  const skipped = [];
  for (const row of list(achievements)) {
    const id = row.JGKGGKEGMJO;
    const title = text[row.CIOOLEGLFAF];
    const group = classOf.get(row.BLLGHMGFLAD);
    if (!title || !group?.name) {
      skipped.push(`${id} (no English title or category)`);
      continue;
    }
    rows.push({
      id: String(id),
      title,
      cat: group.name,
      order: group.order,
      sort: row.MCALIALDGFI,
      ver: firstSeen.get(String(id)) ?? null,
      ...(rewardTier[row.EOKBNPEOIGJ] ? { reward: rewardTier[row.EOKBNPEOIGJ] } : {}),
      desc: text[row.BDEAIGIJDEE],
    });
  }
  rows.sort((a, b) => a.order - b.order || a.sort - b.sort);
  return {
    rows,
    source: `${tables.label} FileCfg/AchievementTemplateTb.json + TextMap_EN (ids, titles, categories, reward tiers); versions from the table's build history ${builds[1]?.version ?? '?'}–${builds.at(-1)?.version ?? '?'}`,
    skipped,
  };
}

async function readWuwa() {
  const repo = 'Arikatsu/WutheringWaves_Data';
  const branches = [];
  for (let page = 1; ; page++) {
    const batch = await githubJson(`https://api.github.com/repos/${repo}/branches?per_page=100&page=${page}`);
    branches.push(...batch);
    if (batch.length < 100) break;
  }
  const releases = branches
    .filter((branch) => /^\d+\.\d+$/.test(branch.name) && Number(branch.name.split('.')[0]) >= 1)
    .sort((a, b) => compareVersions(a.name, b.name));
  const latest = releases.at(-1);
  const files = [
    'BinData/achievement/achievement.json',
    'BinData/achievement/achievementgroup.json',
    'BinData/achievement/achievementcategory.json',
    'BinData/achievement/achievementstarlevel.json',
    'BinData/drop/droppackage.json',
    'Textmaps/en/multi_text/MultiText.json',
  ];
  const [achievements, groups, categories, starLevels, drops, multiText] = await Promise.all(
    files.map((file) => raw(repo, latest.commit.sha, file)),
  );
  // The version an achievement arrived in: the first release branch that has it.
  const firstSeen = new Map();
  for (const branch of releases) {
    const table = await raw(repo, branch.commit.sha, files[0]).catch(() => null);
    for (const row of table ?? []) if (!firstSeen.has(row.Id)) firstSeen.set(row.Id, branch.name);
  }
  const text = new Map(multiText.map((row) => [row.Id, row.Content]));
  const playerCategories = new Set(categories.filter((row) => row.Id >= 1 && row.Id <= 4).map((row) => row.Id));
  const groupOf = new Map(
    groups
      .filter((group) => group.Enable && playerCategories.has(group.Category) && text.get(group.Name))
      .sort((a, b) => a.Category - b.Category || a.Sort - b.Sort || a.Id - b.Id)
      .map((group, order) => [group.Id, { name: text.get(group.Name), order }]),
  );
  const dropOf = new Map(drops.map((row) => [row.Id, row]));
  const astrite = (level) => {
    const drop = dropOf.get(starLevels.find((row) => row.Level === level)?.DropId);
    return drop?.DropPreview?.find((entry) => entry.Key === 3)?.Value;
  };
  const rows = [];
  const skipped = [];
  for (const row of achievements) {
    const group = groupOf.get(row.GroupId);
    if (!group) continue;
    const title = text.get(row.Name);
    if (!title) {
      skipped.push(`${row.Id} (no English title)`);
      continue;
    }
    const reward = astrite(row.Level);
    rows.push({
      id: String(row.Id),
      title,
      cat: group.name,
      order: group.order,
      ver: firstSeen.get(row.Id) ?? null,
      ...(reward ? { reward } : {}),
      ...(row.Hidden === true ? { hidden: true } : {}),
      desc: text.get(row.Desc),
    });
  }
  rows.sort((a, b) => a.order - b.order || Number(a.id) - Number(b.id));
  return {
    rows,
    source: `${repo}@${latest.commit.sha.slice(0, 12)} (branch ${latest.name}) BinData/achievement + drop/droppackage + Textmaps/en; versions from release branches ${releases[0].name}–${latest.name}`,
    skipped,
  };
}

const READERS = { genshin: readGenshin, hsr: readHsr, zzz: readZzz, wuwa: readWuwa };

// ── Writing and checking ───────────────────────────────────────────────────

async function questsOf(game) {
  return QuestCatalogSchema.parse(
    JSON.parse(await readFile(path.join(root, `app/src/data/quests/${game}.json`), 'utf8')),
  ).quests;
}

function toCatalog(game, read, quests) {
  const link = questLinker(quests);
  const categories = [];
  const catIndex = new Map();
  const seen = new Set();
  const duplicates = [];
  const achievements = [];
  for (const row of read.rows) {
    if (seen.has(row.id)) {
      duplicates.push(row.id);
      continue;
    }
    seen.add(row.id);
    const cat = cleanTitle(row.cat, game);
    if (!catIndex.has(cat)) {
      catIndex.set(cat, categories.length);
      categories.push(cat);
    }
    const linked = link(row.desc);
    achievements.push({
      id: row.id,
      title: cleanTitle(row.title, game),
      cat: catIndex.get(cat),
      ...(row.ver ? { ver: String(row.ver).replace(/^v/i, '') } : {}),
      ...(row.reward ? { reward: row.reward } : {}),
      ...(row.hidden ? { hidden: true } : {}),
      ...(linked ? { ...linked, grant: 'auto', conf: 'data' } : {}),
    });
  }
  if (duplicates.length) throw new Error(`${game}: the source repeats ids ${duplicates.join(', ')}.`);
  return {
    game,
    reviewed: new Date().toISOString().slice(0, 10),
    source: read.source,
    tierAFrom: TIER_A_FROM[game],
    categories,
    achievements,
  };
}

/** One achievement per line: compact, and a refresh reads as a small diff. */
function serialize(catalog) {
  const { achievements, ...head } = catalog;
  const top = JSON.stringify(head).slice(0, -1);
  return `${top},"achievements":[\n${achievements.map((item) => JSON.stringify(item)).join(',\n')}\n]}\n`;
}

/** The game's curated Tier A entries, merged into `achievements`; problems name each refused entry. */
function mergeTierA(game, achievements, quests) {
  return applyTierAOverlay(game, achievements, tierA.games[game], quests, TIER_A_FROM[game]);
}

function validate(game, text, quests) {
  const problems = [];
  const parsed = AchievementCatalogSchema.safeParse(JSON.parse(text));
  if (!parsed.success)
    return [
      `${game}: ${parsed.error.issues
        .slice(0, 5)
        .map((issue) => `${issue.path.join('.')} ${issue.message}`)
        .join('; ')}`,
    ];
  const catalog = parsed.data;
  if (catalog.game !== game) problems.push(`${game}: the file says it is ${catalog.game}.`);
  const parts = new Map(quests.map((quest) => [quest.id, new Set(quest.parts.map((part) => part.id))]));
  for (const ach of catalog.achievements) {
    if (ach.quest != null && (!parts.has(ach.quest) || (ach.part != null && !parts.get(ach.quest).has(ach.part))))
      problems.push(
        `${game}: achievement ${ach.id} links to ${ach.quest}${ach.part ? `|${ach.part}` : ''}, which the quest catalog lacks.`,
      );
  }
  const curated = mergeTierA(game, catalog.achievements, quests);
  problems.push(...curated.problems);
  const ids = new Set(tierA.games[game].map((entry) => entry.id));
  const stale = catalog.achievements.filter(
    (ach, index) =>
      (ach.conf === 'curated' && !ids.has(ach.id)) ||
      JSON.stringify(ach) !== JSON.stringify(curated.achievements[index]),
  );
  if (stale.length)
    problems.push(
      `${game}: ${stale.length} achievements disagree with tier-a.json (${stale
        .slice(0, 5)
        .map((ach) => ach.id)
        .join(', ')}). Run node scripts/build-achievement-catalogs.mjs --game ${game}.`,
    );
  const bytes = Buffer.byteLength(text);
  if (bytes > RAW_BUDGET) problems.push(`${game}: ${bytes} bytes; the budget is ${RAW_BUDGET}.`);
  return problems;
}

const tierAParsed = TierAOverlaySchema.safeParse(JSON.parse(await readFile(tierAFile, 'utf8')));
if (!tierAParsed.success) {
  for (const issue of tierAParsed.error.issues.slice(0, 5))
    console.error(`${path.relative(root, tierAFile)}: ${issue.path.join('.')} ${issue.message}`);
  process.exit(1);
}
const tierA = tierAParsed.data;

await mkdir(outDir, { recursive: true });
let failed = false;
for (const game of games) {
  const file = path.join(outDir, `${game}.json`);
  const quests = await questsOf(game);
  let text;
  if (check) {
    text = await readFile(file, 'utf8').catch(() => null);
    if (text == null) {
      console.error(`${path.relative(root, file)} is missing. Run node scripts/build-achievement-catalogs.mjs.`);
      failed = true;
      continue;
    }
  } else {
    const read = await READERS[game]();
    const catalog = toCatalog(game, read, quests);
    text = serialize({ ...catalog, achievements: mergeTierA(game, catalog.achievements, quests).achievements });
    if (read.skipped.length)
      console.warn(
        `${game}: left out ${read.skipped.length} source rows: ${read.skipped.slice(0, 12).join(', ')}${read.skipped.length > 12 ? ', …' : ''}`,
      );
  }
  const problems = validate(game, text, quests);
  if (problems.length) {
    for (const problem of problems) console.error(problem);
    failed = true;
    continue;
  }
  if (!check) await writeFile(file, text);
  const catalog = JSON.parse(text);
  const linked = catalog.achievements.filter((ach) => ach.quest).length;
  const missables = catalog.achievements.filter((ach) => ach.conf === 'curated').length;
  console.log(
    `${game}: ${catalog.achievements.length} achievements, ${catalog.categories.length} categories, ${linked} quest links, ${missables} Tier A (${Buffer.byteLength(text)} B, ${gzipSync(text).length} B gzip)${check ? ' — valid' : ''}.`,
  );
}
if (failed) process.exit(1);
