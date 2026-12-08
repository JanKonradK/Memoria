// Golden parity fixtures for the Rust model (crates/memoria-model).
//
// Runs the shared TypeScript domain (bundled straight from shared/src, so a
// fresh checkout needs only `npm ci`) over representative v14 documents and
// writes, for each case, the exact input text and the exact bytes of
// `JSON.stringify(safeParseAppState(input).data)`. `cargo test` reads the
// committed files offline; this script regenerates them byte for byte.
//
//   node scripts/export-core-goldens.mjs           write the goldens
//   node scripts/export-core-goldens.mjs --check   fail when they are stale
import { mkdtemp, readdir, readFile, rm, writeFile, mkdir } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { build } from 'esbuild';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const out = join(root, 'crates', 'memoria-model', 'tests', 'goldens');
const check = process.argv.includes('--check');

/** shared/src plus the test row builders, bundled to one temporary module. */
async function loadShared() {
  const dir = await mkdtemp(join(tmpdir(), 'memoria-goldens-'));
  const file = join(dir, 'shared.mjs');
  try {
    await build({
      stdin: {
        contents: "export * from './shared/src/index.ts'; export * from './shared/test/helpers.ts';",
        resolveDir: root,
        loader: 'ts',
      },
      bundle: true,
      platform: 'node',
      format: 'esm',
      outfile: file,
      logLevel: 'warning',
    });
    return await import(pathToFileURL(file).href);
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

const S = await loadShared();

// The schema clamps clocks against Date.now() and the merge drops future
// readings, so the whole run happens at one fixed instant. Every clock is
// either well before it or after 2255 (clamped to 0). The Rust tests parse at
// the same instant (manifest `now`).
const GOLDEN_NOW = Date.UTC(2026, 11, 1);
Date.now = () => GOLDEN_NOW;
const FAR_FUTURE = 9_000_000_000_000_000;
const T0 = Date.UTC(2026, 0, 15, 4);
const DAY = 86_400_000;
const clock = (wall, counter = 0, device = 'phone') => ({ wall, counter, device });
const IMAGE =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNgYGD4DwABBAEAwS2OUAAAAABJRU5ErkJggg==';

function settings(over = {}) {
  return { ...S.DEFAULT_SETTINGS, localTz: 'Europe/Warsaw', fieldUpdatedAt: {}, ...over };
}
function state(over = {}) {
  return { ...S.makeState(), settings: settings(), ...over };
}

/** A preset turned into rows the way the app adds an account (app/src/store.ts). */
function presetRows(preset, n) {
  const gameId = `g-${preset.key}`;
  const at = T0 + n;
  const game = {
    id: gameId,
    name: preset.name,
    presetKey: preset.key,
    short: preset.short,
    color: preset.color,
    ...(preset.color2 ? { color2: preset.color2 } : {}),
    ...(preset.color3 ? { color3: preset.color3 } : {}),
    icon: preset.icon,
    platform: preset.platform,
    tz: preset.tz,
    dailyResetHour: preset.dailyResetHour,
    weeklyResetDay: preset.weeklyResetDay,
    monthlyResetDay: preset.monthlyResetDay,
    paused: false,
    sort: n,
    ...(preset.notes ? { notes: preset.notes } : {}),
    ...(preset.processNames ? { processNames: preset.processNames } : {}),
    ...(preset.titleFont ? { titleFont: preset.titleFont } : {}),
    updatedAt: at,
  };
  const resources = preset.resources.map((r, i) => ({
    id: `${gameId}-r${i}`,
    gameId,
    name: r.name,
    cap: r.cap,
    regenMinutes: r.regenMinutes,
    reserveCap: r.reserveCap,
    ...(r.reserveRegenMinutes !== undefined ? { reserveRegenMinutes: r.reserveRegenMinutes } : {}),
    ...(r.kind ? { kind: r.kind } : {}),
    ...(r.reserveLabel ? { reserveLabel: r.reserveLabel } : {}),
    sort: i,
    updatedAt: at,
  }));
  const tasks = preset.tasks.map((t, i) => ({
    id: `${gameId}-t${i}`,
    gameId,
    name: t.name,
    cadence: t.cadence,
    intervalDays: t.intervalDays ?? 1,
    anchorAt: S.presetTaskAnchor(t, at),
    mode: t.mode ?? 'check',
    ...(t.timerDurationMinutes !== undefined ? { timerDurationMinutes: t.timerDurationMinutes } : {}),
    ...(t.timerStepMinutes !== undefined ? { timerStepMinutes: t.timerStepMinutes } : {}),
    ...(t.countTarget !== undefined ? { countTarget: t.countTarget } : {}),
    ...(t.mode === 'timer' ? { timerEndsAt: null } : {}),
    ...(t.core !== undefined ? { core: t.core } : {}),
    ...(t.timelineLinked !== undefined ? { timelineLinked: t.timelineLinked } : {}),
    presetTaskKey: t.key,
    sort: i,
    updatedAt: at,
  }));
  const chips = (preset.chips ?? []).map((c, i) => ({
    id: `${gameId}-c${i}`,
    gameId,
    label: c.label,
    delta: c.delta,
    sort: i,
    updatedAt: at,
  }));
  return { game, resources, tasks, chips };
}

function presetState() {
  const rows = S.PRESETS.map(presetRows);
  return state({
    games: rows.map((r) => r.game),
    resources: rows.flatMap((r) => r.resources),
    tasks: rows.flatMap((r) => r.tasks),
    chips: rows.flatMap((r) => r.chips),
  });
}

/** Every optional field of every row, filled. */
function fullState() {
  const sync = (wall, device = 'pc-main') => ({ updatedAt: wall, hlc: clock(wall, 2, device), deviceId: device });
  return state({
    games: [
      S.makeGame({
        ...sync(T0),
        id: 'g1',
        presetKey: 'genshin',
        accountLabel: 'Main EU',
        color2: '#d8c9b4',
        color3: '#7a5c2e',
        image: IMAGE,
        server: 'eu',
        notes: 'Verify reset time.',
        processNames: ['GenshinImpact', 'YuanShen'],
        titleFont: "'Cinzel', serif",
        cardLayout: [{ id: 'resource:r1' }, { id: 'task:t1', hidden: true }, { id: 'events' }, { id: 'quick-spend' }],
        savings: {
          currency: 12_840,
          tickets: 7,
          takenAt: T0,
          participation: 0.85,
          pullCost: 160,
          perDay: 95.5,
          goals: [{ id: 'goal1', label: 'Next banner', targetPulls: 90, deadline: T0 + 20 * DAY, eventId: 'e1' }],
          monthlyPass: true,
          monthlyPassEnds: T0 + 12 * DAY,
          battlePass: false,
        },
        pity: {
          tracks: {
            character: {
              count: 42,
              guaranteed: true,
              log: [{ id: 'p1', at: T0 - DAY, pity: 77, outcome: 'lost', name: 'Diluc' }],
            },
            weapon: { count: 3, guaranteed: false, log: [] },
          },
        },
        codes: [
          {
            id: 'code1',
            code: 'GENSHINGIFT',
            rewards: '60 Primogems',
            expiresAt: T0 + 7 * DAY,
            redeemUrl: 'https://genshin.hoyoverse.com/en/gift?code=GENSHINGIFT',
            redeemed: true,
            addedAt: T0,
          },
        ],
      }),
    ],
    resources: [
      S.makeResource({
        ...sync(T0),
        reserveCap: 2400,
        reserveRegenMinutes: 18,
        kind: 'regen',
        reserveLabel: 'Reserve',
        deleted: false,
      }),
      S.makeResource({ id: 'r2', name: 'Condensed Resin', cap: 5, regenMinutes: 0, kind: 'counter', sort: 1 }),
    ],
    snapshots: [
      S.makeSnapshot({
        ...sync(T0 + 1),
        value: 157.5,
        takenAt: T0,
        reserve: 12,
        provenance: { kind: 'screenshot', provider: 'windows-ocr', observedAt: T0, importedAt: T0 + 5, batchId: 'b1' },
      }),
      S.makeSnapshot({ id: 's2', value: 3, takenAt: T0 + 60_000 }),
    ],
    tasks: [
      S.makeTask({
        ...sync(T0),
        mode: 'timer',
        timerDurationMinutes: 1200,
        timerStepMinutes: 60,
        timerEndsAt: T0 + 3_600_000,
        timelineLinked: false,
        timelineMatch: 'abyss',
        presetTaskKey: 'expeditions',
        core: true,
      }),
      S.makeTask({ id: 't2', mode: 'timer', timerEndsAt: null, sort: 1 }),
      S.makeTask({ id: 't3', cadence: 'weekly', mode: 'count', countTarget: 3, sort: 2.5 }),
    ],
    completions: [
      {
        ...sync(T0 + 2),
        id: 't3|2026-W03',
        taskId: 't3',
        periodKey: '2026-W03',
        done: false,
        countDone: 2,
        provenance: { kind: 'manual', observedAt: T0, importedAt: T0 },
      },
    ],
    events: [
      S.makeEvent({
        ...sync(T0),
        category: 'teyvat',
        bannerKind: 'character',
        sort: 3,
        start: T0,
        end: T0 + 21 * DAY,
        dailyTouch: true,
        reward: 1600,
        done: false,
        pinned: true,
        parts: 4,
        partsDone: 1,
        notes: 'Phase 1',
        sourceKey: 'genshin:21788',
        seedHash: 'a1b2c3',
      }),
    ],
    chips: [{ ...sync(T0), id: 'c1', gameId: 'g1', label: 'Domain', delta: -20, sort: 0 }],
    alertRules: [
      { ...sync(T0), id: 'a1', gameId: null, type: 'energy_cap', thresholdMinutes: 30, enabled: true },
      { updatedAt: T0, id: 'a2', gameId: 'g1', type: 'event_end', thresholdMinutes: 1440, enabled: false },
    ],
    reminders: [
      { ...sync(T0), id: 'm1', gameId: 'g1', message: 'Spend resin', at: T0 + DAY, repeatDays: 7, style: 'alarm' },
      { updatedAt: T0, id: 'm2', gameId: null, message: 'Once', at: T0 + 2 * DAY },
    ],
    questMarks: [
      { ...sync(T0), id: 'g1|archon-ch7', gameId: 'g1', questId: 'archon-ch7', state: 'done' },
      { updatedAt: T0, id: 'g1|archon-ch7|2', gameId: 'g1', questId: 'archon-ch7', partId: '2', state: 'partial' },
    ],
    customQuests: [
      {
        ...sync(T0),
        id: 'q1',
        gameId: 'g1',
        title: 'Hidden chests',
        kind: 'world',
        series: 'Natlan',
        characters: ['Mualani', 'Kinich'],
        parts: [
          { id: 'p1', title: 'North' },
          { id: 'p2', title: 'South' },
        ],
        notes: 'Use the map.',
        parentRef: 'archon-ch7|2',
        nodeKind: 'task',
        parentTitle: 'Act V',
      },
    ],
    notes: [
      {
        ...sync(T0),
        id: 'n1',
        gameId: 'g1',
        title: 'Plan',
        body: '- [ ] Farm\n- [x] Craft',
        color: 'violet',
        pinned: true,
        sort: 2,
        attachRef: 'my:q1',
      },
      { updatedAt: T0, id: 'n2', gameId: null, title: '', body: '', sort: 1 },
    ],
    achievementLedgers: [
      {
        ...sync(T0),
        id: S.achievementLedgerId('g1'),
        gameId: 'g1',
        e: { 81001: [1, T0, 0, 'phone'], wonder: [3, T0 + 1, 1, 'pc'], 2: [0, T0 + 2, 0, 'phone'] },
      },
    ],
    settings: settings({
      ...sync(T0),
      quietStart: 60,
      quietEnd: 480,
      quietHoursChosen: true,
      sleepHours: 7.5,
      digestAt: 1260,
      notificationStyles: { energy: 'silent', daily: 'alarm', digest: 'gentle' },
      alarmTone: 'chime',
      alarmFreeWindows: [{ id: 'w1', label: 'Work', start: 540, end: 1020, days: [1, 2, 3, 4, 5] }],
      seedImportedVersion: '2026-01-10',
      remoteFeedVersion: {
        generatedAt: '2026-01-12T09:30:00.123+02:00',
        seedUpdated: '2026-01-12',
        revision: 'r42',
        receivedAt: T0,
      },
      catchUpSeen: { genshin: ['d1@2', 'd2@1'], hsr: [] },
      fieldHlc: { quietStart: clock(T0, 1, 'pc'), localTz: clock(T0 - 1, 0, 'phone') },
      fieldUpdatedAt: { quietStart: T0, localTz: T0 - 1, digestAt: FAR_FUTURE },
    }),
  });
}

/** Devices whose names order differently by UTF-16 code unit and by code point. */
function unicodeState() {
  const devices = ['😀 Pixel', '｡ Tablet', 'Zoë’s PC', '日本のPC', 'ä'];
  return state({
    games: [
      S.makeGame({
        name: 'Honkai: Star Rail — 崩坏 🚂',
        // 20 code points (40 UTF-16 units) is exactly max(20).
        short: '🎮'.repeat(20),
        icon: '⚔️',
        notes: 'Quotes " and \\ backslash, tab\t, nul\u0000, unit\u001f, del\u007f, line sep, bom﻿, 𝒳',
        codes: [{ id: 'c1', code: '﻿　 STARRAIL \n', addedAt: T0 }],
        hlc: clock(T0, 0, devices[0]),
        deviceId: devices[0],
      }),
    ],
    notes: devices.map((device, i) => ({
      id: `n${i}`,
      gameId: null,
      title: `Note from ${device}`,
      body: 'مرحبا • שלום • é • 👩‍👩‍👧‍👦',
      sort: i,
      updatedAt: T0 + i,
      hlc: clock(T0, 0, device),
      deviceId: device,
    })),
    settings: settings({
      deviceId: devices[0],
      hlc: clock(T0, 3, devices[0]),
      fieldHlc: Object.fromEntries(S.SETTINGS_FIELDS.map((field, i) => [field, clock(T0, i, devices[i % 5])])),
      catchUpSeen: { genshin: ['🎉@1'] },
    }),
  });
}

/** Integer and fractional numbers, written as the literal forms other JSON writers use. */
const numbersText = `{"schemaVersion":14,"games":[{"id":"g1","name":"N","short":"N","color":"#fff","icon":"x",
"platform":"pc","tz":"UTC","dailyResetHour":4.0,"weeklyResetDay":1E0,"monthlyResetDay":28,"paused":false,
"sort":-0,"updatedAt":1.0e3}],"resources":[
{"id":"r1","gameId":"g1","name":"a","cap":1e21,"regenMinutes":0.1,"reserveCap":5e-324,"sort":1.7976931348623157e308,"updatedAt":0},
{"id":"r2","gameId":"g1","name":"b","cap":123456789012345680000,"regenMinutes":1e-7,"reserveCap":0.000001,"sort":-1.5,"updatedAt":9007199254740991},
{"id":"r3","gameId":"g1","name":"c","cap":100000000000000000000,"regenMinutes":0.30000000000000004,"reserveCap":2.5,"sort":-0.0,"updatedAt":-0},
{"id":"r4","gameId":"g1","name":"d","cap":9007199254740993,"regenMinutes":1.5e300,"reserveCap":4.35,"reserveRegenMinutes":1e-6,"sort":-1e-7,"updatedAt":1}],
"snapshots":[{"id":"s1","resourceId":"r1","value":0.1e1,"takenAt":17e11,"reserve":12345.678}],
"tasks":[],"completions":[],"events":[],"chips":[{"id":"c1","gameId":"g1","label":"x","delta":-1e-300,"sort":1e-6,"updatedAt":0}],
"alertRules":[],"reminders":[],"settings":{"quietStart":null,"quietEnd":null,"localTz":"UTC","sleepHours":8.25,"updatedAt":0}}`.replace(
  /\n/g,
  '',
);

/** Shuffled keys, unknown keys at every level, duplicates, `__proto__` and index-like record keys. */
const keyOrderText = JSON.stringify({
  extra: { nested: true },
  settings: {
    fieldUpdatedAt: '@FIELDS@',
    localTz: 'UTC',
    sleepHours: 8,
    unknownSetting: 'x',
    quietEnd: null,
    quietStart: 30,
    updatedAt: 5,
  },
  reminders: [],
  games: [
    {
      zzz: 1,
      updatedAt: 7,
      tz: 'Asia/Shanghai',
      sort: 1,
      short: 'K',
      platform: 'mobile',
      paused: true,
      name: 'Keys',
      monthlyResetDay: 1,
      weeklyResetDay: 1,
      icon: '🗝️',
      id: 'g1',
      dailyResetHour: 4,
      color: '#000',
      hideProgressRing: true,
      savings: { tickets: 1, currency: 2, takenAt: 3, legacy: 1 },
      pity: { tracks: { weapon: { count: 1 }, character: { log: [], count: 2, guaranteed: true } } },
    },
  ],
  alertRules: [],
  chips: [],
  events: [],
  completions: [],
  tasks: [],
  snapshots: [
    {
      takenAt: 1,
      value: 2,
      resourceId: 'r1',
      id: 's1',
      provenance: { importedAt: 1, observedAt: 1, kind: 'estimate', note: 1 },
    },
  ],
  resources: [],
  achievementLedgers: [{ e: '@ENTRIES@', gameId: 'g1', id: 'ach:g1', updatedAt: 1 }],
  schemaVersion: 14,
})
  // Raw text JSON.stringify cannot write: duplicate keys, own `__proto__` keys,
  // and index-like keys after named ones (JS objects list them first).
  .replace('"zzz":1,', '"name":"First","zzz":1,"__proto__":{"polluted":true},')
  .replace(
    '"@FIELDS@"',
    '{"10":1,"quietStart":2,"__proto__":9,"2":3,"01":4,"-1":5,"4294967294":6,"4294967295":7,"1.5":8,"quietStart":11}',
  )
  .replace('"@ENTRIES@"', '{"z":[1,1,0,"a"],"10":[2,1,0,"a"],"9":[3,1,0,"a"],"a":[0,1,0,"a"],"z":[2,2,0,"b"]}')
  .replace('"localTz":"UTC",', '"localTz":"UTC","localTz":"Asia/Tokyo",');

/** Only required keys; every optional and defaulted key is left out. */
const minimalText = JSON.stringify({
  games: [
    S.makeGame({ savings: { currency: 1, tickets: 0, takenAt: 1 }, pity: { tracks: { standard: { count: 0 } } } }),
  ],
  resources: [],
  snapshots: [{ id: 's1', resourceId: 'r1', value: 0, takenAt: 0 }],
  tasks: [],
  completions: [],
  events: [],
  chips: [],
  alertRules: [],
  reminders: [],
  settings: { quietStart: null, quietEnd: null, localTz: 'UTC', sleepHours: 8, updatedAt: 0 },
});

/** Deleted rows as the merge leaves them, slimmed down after their retention window. */
function tombstoneState() {
  const at = T0 - 40 * DAY;
  const full = fullState();
  const dead = (row) => ({ ...row, deleted: true, updatedAt: at, hlc: clock(at, 1, 'phone') });
  const base = {
    ...full,
    games: [...full.games, dead(S.makeGame({ id: 'g-dead', name: 'Gone' }))],
    tasks: full.tasks.map((task, i) => (i === 2 ? dead(task) : task)),
    events: [...full.events, dead(S.makeEvent({ id: 'e-dead', notes: 'long gone' }))],
    notes: full.notes.map(dead),
    reminders: full.reminders.map((r, i) => (i ? dead(r) : r)),
    customQuests: full.customQuests.map(dead),
    completions: full.completions.map(dead),
    resources: full.resources.map((r, i) => (i ? dead(r) : r)),
  };
  return S.slimTombstones(base, T0);
}

/** Two devices' edits merged by the shared rules, then compacted like the PC core does. */
function mergedState() {
  const full = fullState();
  const phone = {
    ...full,
    games: full.games.map((g) => ({
      ...g,
      name: 'Renamed on phone',
      updatedAt: T0 + 10,
      hlc: clock(T0 + 10, 0, '📱 phone'),
    })),
    notes: [
      ...full.notes,
      { id: 'n3', gameId: 'g1', title: 'Phone', body: 'x', sort: 3, updatedAt: T0 + 9, hlc: clock(T0 + 9) },
    ],
    settings: {
      ...full.settings,
      quietStart: 90,
      fieldHlc: { ...full.settings.fieldHlc, quietStart: clock(T0 + 5, 0, '📱 phone') },
    },
  };
  return S.compactState(S.mergeState(S.normalizeState(full), S.normalizeState(phone)), T0 - 90 * DAY);
}

/** A schema 13 document migrated by normalizeState: event progress becomes `ev:` quest marks. */
function migratedState() {
  const v13 = { ...state(), schemaVersion: 13, games: [S.makeGame()] };
  delete v13.achievementLedgers;
  v13.events = [
    S.makeEvent({ id: 'e1', sourceKey: 'genshin:21970', done: true, updatedAt: 70, hlc: clock(70, 3) }),
    S.makeEvent({ id: 'e2', partsDone: 2, parts: 3, updatedAt: 80, hlc: clock(80) }),
  ];
  return S.normalizeState(v13);
}

/** Actions applied and stamped the way the PC core applies a phone queue. */
function actionState() {
  let next = S.normalizeState(presetState());
  const before = next;
  const resin = next.resources.find((r) => r.gameId === 'g-genshin' && r.kind !== 'counter');
  const daily = next.tasks.find((t) => t.gameId === 'g-genshin');
  const ctx = { via: 'action', now: T0 + DAY, makeId: () => 'snap-1', device: 'pc' };
  for (const action of [
    { kind: 'energy.set', resourceId: resin.id, value: 120 },
    { kind: 'daily.complete', taskId: daily.id, periodKey: '2026-01-16', done: true },
    { kind: 'track.mark', gameId: 'g-genshin', ref: 'ach:81026', state: 'done' },
    { kind: 'track.mark', gameId: 'g-genshin', ref: 'ach:wonders-1', state: 'skipped' },
  ])
    next = S.applyAction(next, action, ctx).state;
  return S.stampChanges(before, next, S.emptyHistory('pc'), T0 + DAY).state;
}

const ok = [
  ['empty', 'emptyState() with a fixed home zone', state()],
  [
    'helpers',
    'shared/test/helpers.ts row builders',
    state({
      games: [S.makeGame()],
      resources: [S.makeResource()],
      snapshots: [S.makeSnapshot()],
      tasks: [S.makeTask()],
      events: [S.makeEvent()],
    }),
  ],
  ['presets', 'every bundled preset as the app adds it (energy, reserve, condensed counters, timers)', presetState()],
  ['full', 'every optional field of every row', fullState()],
  ['unicode', 'emoji and surrogate-pair device names, escapes, JS whitespace trim', unicodeState()],
  ['numbers', 'integral and fractional literal forms, -0, 1e21, subnormals', numbersText],
  ['key-order', 'shuffled and unknown keys, duplicates, __proto__, index-like record keys', keyOrderText],
  ['minimal', 'required keys only; defaults filled by the schema', minimalText],
  ['tombstones', 'slimTombstones over deleted rows', tombstoneState()],
  ['merged', 'mergeState of two devices, then compactState', mergedState()],
  ['migrated', 'normalizeState of a schema 13 document', migratedState()],
  ['actions', 'applyAction + stampChanges (snapshots, completions, achievement ledger)', actionState()],
];

/** Each reject case is a valid document with one change the schema refuses. */
function broken(change) {
  const doc = JSON.parse(JSON.stringify(fullState()));
  change(doc);
  return doc;
}
const reject = [
  ['null-optional', 'null for an optional, non-nullable key', broken((d) => (d.games[0].color2 = null))],
  ['missing-required', 'a required key left out', broken((d) => delete d.games[0].name)],
  ['missing-nullable', 'a required nullable key left out', broken((d) => delete d.settings.quietStart)],
  ['wrong-type', 'a string where a number belongs', broken((d) => (d.tasks[0].sort = '1'))],
  ['fraction-int', 'a fraction in an integer field', broken((d) => (d.events[0].start = 1.5))],
  ['unsafe-int', 'an integer past Number.MAX_SAFE_INTEGER', broken((d) => (d.games[0].updatedAt = 2 ** 53))],
  ['range', 'an hour past 23', broken((d) => (d.games[0].dailyResetHour = 24))],
  [
    'code-point-length',
    'zod counts code points: 21 emoji are over max(20)',
    broken((d) => (d.games[0].short = '🎮'.repeat(21))),
  ],
  ['enum', 'an unknown platform', broken((d) => (d.games[0].platform = 'console'))],
  ['schema-15', 'a newer schema', broken((d) => (d.schemaVersion = 15))],
  ['schema-0', 'schema 0', broken((d) => (d.schemaVersion = 0))],
  ['schema-fraction', 'schema 14.5', broken((d) => (d.schemaVersion = 14.5))],
  ['ledger-id', 'a ledger id that does not name its game', broken((d) => (d.achievementLedgers[0].id = 'ach:g2'))],
  ['ledger-key', 'an achievement id with a space', broken((d) => (d.achievementLedgers[0].e['a b'] = [1, 1, 0, 'x']))],
  ['ledger-code', 'an achievement state code of 4', broken((d) => (d.achievementLedgers[0].e.x = [4, 1, 0, 'x']))],
  [
    'ledger-tuple',
    'a five-element achievement entry',
    broken((d) => (d.achievementLedgers[0].e.x = [1, 1, 0, 'x', 1])),
  ],
  [
    'notification-kind',
    'an unknown notification kind',
    broken((d) => (d.settings.notificationStyles.lunch = 'silent')),
  ],
  ['pity-key', 'an uppercase pity track id', broken((d) => (d.games[0].pity.tracks.Character = { count: 1 }))],
  [
    'pity-tracks',
    'nine pity tracks',
    broken((d) =>
      Object.assign(d.games[0].pity.tracks, Object.fromEntries('abcdefgh'.split('').map((k) => [k, { count: 0 }]))),
    ),
  ],
  ['image-url', 'a web address as a game image', broken((d) => (d.games[0].image = 'https://example.com/a.png'))],
  ['redeem-http', 'a plain-http redeem link', broken((d) => (d.games[0].codes[0].redeemUrl = 'http://example.com'))],
  ['code-blank', 'a redemption code that trims to nothing', broken((d) => (d.games[0].codes[0].code = ' 　﻿ '))],
  [
    'datetime-seconds',
    'a feed time without seconds',
    broken((d) => (d.settings.remoteFeedVersion.generatedAt = '2026-01-12T09:30Z')),
  ],
  [
    'datetime-future',
    'a feed published after now',
    broken((d) => (d.settings.remoteFeedVersion.generatedAt = '2255-01-01T00:00:00Z')),
  ],
  ['layout-id', 'a card layout id outside its grammar', broken((d) => (d.games[0].cardLayout[0].id = 'resource:'))],
  ['seed-version', 'a seed stamp that is not a date', broken((d) => (d.settings.seedImportedVersion = '2026-1-10'))],
  ['hlc-max', 'an HLC wall at Number.MAX_SAFE_INTEGER', broken((d) => (d.games[0].hlc.wall = Number.MAX_SAFE_INTEGER))],
  ['top-level-array', 'an array instead of a document', []],
];

/** JS semantics the Rust primitives must reproduce: number printing, Math.round, compareHlc. */
function semantics() {
  let seed = 0x9e3779b9;
  const random = () => {
    seed ^= seed << 13;
    seed ^= seed >>> 17;
    seed ^= seed << 5;
    return (seed >>> 0) / 2 ** 32;
  };
  const view = new DataView(new ArrayBuffer(8));
  const randomDouble = () => {
    view.setUint32(0, (random() * 2 ** 32) >>> 0);
    view.setUint32(4, (random() * 2 ** 32) >>> 0);
    return view.getFloat64(0);
  };
  const numbers = [
    0,
    -0,
    1,
    -1,
    0.1,
    0.2,
    0.3,
    1 / 3,
    2 / 3,
    1e21,
    1e20,
    123456789012345680000,
    1e-6,
    1e-7,
    1.5e-7,
    5e-324,
    1.7976931348623157e308,
    2 ** 53,
    2 ** 53 - 1,
    2 ** 64,
    4.35,
    0.000001234,
    1234.5678,
    100,
    1e100,
    9.999999999999999e22,
  ];
  for (let i = 0; i < 400; i++) {
    const d = randomDouble();
    if (Number.isFinite(d)) numbers.push(d);
    numbers.push(Math.round(random() * 1e6) / 100, (random() - 0.5) * 10 ** Math.floor(random() * 40 - 20));
  }
  const show = (n) => (Object.is(n, -0) ? '-0' : JSON.stringify(n));
  const halves = [-2.5, -1.5, -0.5, -0.49999999999999994, 0.49999999999999994, 0.5, 1.5, 2.5, -0.4, 0.4];
  const roundInputs = [...halves, 4503599627370495.5, -4503599627370495.5, 2 ** 52 + 1, 1e300, -1e300];
  for (let i = 0; i < 200; i++) roundInputs.push((random() - 0.5) * 2000, Math.floor((random() - 0.5) * 200) + 0.5);
  const devices = ['😀', '｡', 'a', 'ä', 'Z', '𝒳', '￿', 'phone', 'Phone', '📱 phone', '日本'];
  const pairs = devices.flatMap((a) => devices.map((b) => [clock(1, 0, a), clock(1, 0, b)]));
  pairs.push([clock(2, 0, 'a'), clock(1, 9, 'z')], [clock(1, 1, 'a'), clock(1, 0, 'z')]);
  return {
    numbers: numbers.map((n) => [show(n), JSON.stringify(n)]),
    round: roundInputs.map((n) => [show(n), show(Math.round(n))]),
    hlc: pairs.map(([a, b]) => [a, b, Math.sign(S.compareHlc(a, b))]),
  };
}

const files = new Map();
const manifest = { schemaVersion: S.CURRENT_SCHEMA_VERSION, now: GOLDEN_NOW, cases: [] };
for (const [name, source, doc] of ok) {
  const input = typeof doc === 'string' ? doc : JSON.stringify(doc);
  const parsed = S.safeParseAppState(JSON.parse(input));
  if (!parsed.success) throw new Error(`${name}: expected a valid document: ${parsed.error}`);
  files.set(`${name}.input.golden`, input);
  files.set(`${name}.output.golden`, JSON.stringify(parsed.data));
  manifest.cases.push({ name, expect: 'ok', source });
}
for (const [name, source, doc] of reject) {
  const input = JSON.stringify(doc);
  const parsed = S.safeParseAppState(JSON.parse(input));
  if (parsed.success) throw new Error(`${name}: expected the schema to reject it`);
  files.set(`reject-${name}.input.golden`, input);
  manifest.cases.push({ name: `reject-${name}`, expect: 'reject', source, error: parsed.error });
}
files.set('semantics.golden', JSON.stringify(semantics()));
files.set('manifest.golden', JSON.stringify(manifest));

await mkdir(out, { recursive: true });
const stale = [];
const existing = new Set((await readdir(out)).filter((file) => file.endsWith('.golden')));
for (const [file, text] of files) {
  existing.delete(file);
  const path = join(out, file);
  const current = await readFile(path, 'utf8').catch(() => null);
  if (current === text) continue;
  if (check) stale.push(file);
  else await writeFile(path, text);
}
for (const file of existing) {
  if (check) stale.push(file);
  else await rm(join(out, file));
}
if (stale.length) {
  console.error(`Stale goldens: ${stale.join(', ')}. Run node scripts/export-core-goldens.mjs.`);
  process.exit(1);
}
console.log(
  `${check ? 'Checked' : 'Wrote'} ${manifest.cases.length} cases (${ok.length} ok, ${reject.length} reject) in ${out}`,
);
