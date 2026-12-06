import { describe, expect, it } from 'vitest';
import {
  activePassiveBonuses,
  buildWrapUp,
  filterTodayPlanByMode,
  explainOrder,
  lossProjection,
  maintenanceVerdict,
  parseQuickEntry,
  preTripBurnList,
  safeUntilVerdict,
  selectNextNBudget,
  spendToAvoidLoss,
  stepEffort,
} from '../src/qol';
import { todaySteps } from '../src/today-steps';
import type { StoryLeaf } from '../src/tree';
import type { AppState } from '../src/types';
import { makeEvent, makeGame, makeResource, makeSnapshot, makeState, makeTask } from './helpers';

const NOW = Date.parse('2026-12-06T12:00:00Z');
const MIN = 60_000;
const HOUR = 60 * MIN;

/** Resin 8 minutes a point, cap 200; read at `value` right now. */
function withResin(value: number, over: Partial<AppState> = {}, resource = {}) {
  return makeState({
    games: [makeGame({ id: 'g1', name: 'Genshin Impact', short: 'Genshin', presetKey: 'genshin', tz: 'Etc/GMT-8' })],
    resources: [makeResource({ id: 'r1', name: 'Original Resin', ...resource })],
    snapshots: [makeSnapshot({ id: 's1', resourceId: 'r1', value, takenAt: NOW })],
    ...over,
    settings: { ...makeState().settings, localTz: 'UTC', ...(over.settings ?? {}) },
  });
}

const maint = (start: number, end: number) =>
  makeEvent({ id: 'm1', gameId: 'g1', name: 'Maintenance', type: 'maintenance', start, end });

describe('maintenanceVerdict', () => {
  it('reports a live window with its end', () => {
    const state = withResin(100, { events: [maint(NOW - HOUR, NOW + 4 * HOUR)] });
    expect(maintenanceVerdict(state, state.games[0]!, NOW)).toMatchObject({ kind: 'live', endsAt: NOW + 4 * HOUR });
  });

  it('ignores maintenance more than 48 hours out', () => {
    const state = withResin(100, { events: [maint(NOW + 49 * HOUR, NOW + 54 * HOUR)] });
    expect(maintenanceVerdict(state, state.games[0]!, NOW)).toBeNull();
  });

  it('is upcoming when the bar has room through the window', () => {
    const state = withResin(0, { events: [maint(NOW + 2 * HOUR, NOW + 7 * HOUR)] });
    expect(maintenanceVerdict(state, state.games[0]!, NOW)).toMatchObject({
      kind: 'upcoming',
      startsAt: NOW + 2 * HOUR,
      durationMs: 5 * HOUR,
    });
  });

  it('asks for a spend when the bar would overcap during the window', () => {
    // 190 at start, 5h = 37.5 points; cap 200 leaves 10 of room.
    const state = withResin(190, { events: [maint(NOW, NOW + 5 * HOUR)].map((e) => ({ ...e, start: NOW + 1 })) });
    const verdict = maintenanceVerdict(state, state.games[0]!, NOW);
    expect(verdict).toMatchObject({ kind: 'overcap', resourceId: 'r1', resourceName: 'Original Resin' });
    expect(verdict?.kind === 'overcap' && verdict.spendNeeded).toBe(28);
  });

  it('lets a reserve bank the overflow before asking for a spend', () => {
    const events = [maint(NOW + 1, NOW + 5 * HOUR)];
    const banked = withResin(190, { events }, { reserveCap: 60, reserveRegenMinutes: 16 });
    expect(maintenanceVerdict(banked, banked.games[0]!, NOW)?.kind).toBe('upcoming');
  });
});

describe('safeUntilVerdict and lossProjection', () => {
  it('says when the bar caps', () => {
    const state = withResin(190);
    // 10 points × 8 min = 80 min.
    expect(safeUntilVerdict(state, state.games[0]!, NOW)).toMatchObject({
      kind: 'safe',
      at: NOW + 80 * MIN,
      label: 'Safe until 13:20',
    });
  });

  it('says Caps now for a full bar with no reserve', () => {
    const state = withResin(200);
    expect(safeUntilVerdict(state, state.games[0]!, NOW)?.label).toBe('Caps now');
  });

  it('pushes the loss out by the reserve while it banks', () => {
    const state = withResin(200, {}, { reserveCap: 60, reserveRegenMinutes: 16 });
    const loss = lossProjection(state.resources[0]!, state.snapshots[0], state.games[0], NOW)!;
    expect(loss).toMatchObject({ capAt: NOW, lossAt: NOW + 60 * 16 * MIN, banks: true });
    expect(safeUntilVerdict(state, state.games[0]!, NOW)?.label).toMatch(/^Banks to reserve until /);
  });

  it('says No reading without a snapshot, and lets maintenance lead', () => {
    const none = withResin(0, { snapshots: [] });
    expect(safeUntilVerdict(none, none.games[0]!, NOW)?.label).toBe('No reading');
    const live = withResin(0, { events: [maint(NOW - HOUR, NOW + HOUR)] });
    expect(safeUntilVerdict(live, live.games[0]!, NOW)).toMatchObject({
      kind: 'maintenance',
      label: 'Maintenance · back 13:00',
    });
  });

  it('explains the order in one line', () => {
    const state = withResin(190);
    expect(explainOrder(state, state.games[0]!, NOW)).toBe('Original Resin caps in 1h 20m: its soonest deadline');
    const paused = { ...state.games[0]!, paused: true };
    expect(explainOrder(state, paused, NOW)).toBe('Paused: listed last');
  });

  it('spends nothing when there is room', () => {
    const state = withResin(0);
    expect(spendToAvoidLoss(state.resources[0]!, state.snapshots[0], state.games[0], NOW, NOW + HOUR)).toBe(0);
  });
});

describe('filterTodayPlanByMode', () => {
  const state = withResin(150, {
    tasks: [
      makeTask({ id: 'core', gameId: 'g1', name: 'Commissions', core: true }),
      makeTask({ id: 'weekly', gameId: 'g1', name: 'Boss', cadence: 'weekly' }),
    ],
    events: [
      makeEvent({
        id: 'ev1',
        gameId: 'g1',
        name: 'Soon event',
        type: 'event',
        start: NOW - HOUR,
        end: NOW + 20 * HOUR,
      }),
    ],
  });
  const plan = todaySteps(state, NOW);
  const keys = (filtered: typeof plan) => filtered.groups.flatMap((group) => group.steps.map((step) => step.key));

  it('returns the plan untouched on full', () => {
    expect(filterTodayPlanByMode(plan, { pace: 'full' }, state, NOW)).toBe(plan);
  });

  it('keeps only cap-imminent energy, core dailies and events within a day on minimum', () => {
    const filtered = filterTodayPlanByMode(plan, { pace: 'minimum' }, state, NOW);
    // Resin caps in 6h40m: not imminent.
    expect(keys(filtered)).toEqual(expect.arrayContaining(['task:core', 'event:ev1']));
    expect(keys(filtered)).not.toContain('energy:r1');
    expect(filtered.open).toBe(keys(filtered).length);
  });

  it('keeps energy on balanced', () => {
    expect(keys(filterTodayPlanByMode(plan, { pace: 'balanced' }, state, NOW))).toContain('energy:r1');
  });

  it('reads Away as minimum while it lasts', () => {
    const away = filterTodayPlanByMode(plan, { pace: 'full', awayUntil: NOW + HOUR }, state, NOW);
    expect(keys(away)).not.toContain('energy:r1');
    expect(filterTodayPlanByMode(plan, { pace: 'full', awayUntil: NOW - 1 }, state, NOW)).toBe(plan);
  });

  it('focuses on one game', () => {
    const focus = filterTodayPlanByMode(plan, { pace: 'focus', focusGameId: 'other' }, state, NOW);
    expect(focus).toBe(plan);
    const mine = filterTodayPlanByMode(plan, { pace: 'focus', focusGameId: 'g1' }, state, NOW);
    expect(mine.open).toBe(plan.open);
  });
});

describe('preTripBurnList', () => {
  it('lists bars that lose regen and events that end before the trip is over', () => {
    const state = withResin(150, {
      events: [
        makeEvent({ id: 'a', gameId: 'g1', name: 'Ends first', type: 'event', start: NOW - HOUR, end: NOW + 5 * HOUR }),
        makeEvent({ id: 'b', gameId: 'g1', name: 'Later', type: 'event', start: NOW - HOUR, end: NOW + 99 * HOUR }),
      ],
    });
    const list = preTripBurnList(state, NOW, NOW + 24 * HOUR);
    expect(list.energy).toEqual([
      expect.objectContaining({ resourceId: 'r1', capAt: NOW + 50 * 8 * MIN, spendNeeded: 130 }),
    ]);
    expect(list.events.map((item) => item.eventId)).toEqual(['a']);
  });
});

describe('selectNextNBudget', () => {
  const state = withResin(200, {
    tasks: [makeTask({ id: 't1', gameId: 'g1' }), makeTask({ id: 't2', gameId: 'g1', name: 'Second' })],
  });
  const plan = todaySteps(state, NOW);
  const leaf: StoryLeaf = {
    ref: 'q|1',
    questId: 'q',
    partId: '1',
    title: 'Part',
    questTitle: 'Q',
    series: null,
    reason: 'chain',
  };

  it('packs the most urgent steps that fit', () => {
    const five = selectNextNBudget(plan, [leaf], 5);
    // The full bar (15m) does not fit; two ticks (2m each) do.
    expect(five.steps.map((step) => step.kind)).toEqual(['task', 'task']);
    expect(five.totalMinutes).toBe(4);
    expect(five.remainingCount).toBe(1);
    expect(five.storyLeaves).toEqual([]);
  });

  it('adds the next story leaf when there is room', () => {
    const big = selectNextNBudget(plan, [leaf], 60);
    expect(big.storyLeaves).toEqual([leaf]);
    expect(big.totalMinutes).toBe(15 + 2 + 2 + 30);
    expect(stepEffort(plan.groups[0]!.steps[0]!)).toBe('m');
  });
});

describe('buildWrapUp', () => {
  it('skips short sessions', () => {
    const state = withResin(100);
    expect(buildWrapUp(state, 'g1', NOW - 2 * MIN, NOW, NOW)).toBeNull();
  });

  it('summarises the session and names the next game', () => {
    const state = withResin(100, {
      games: [
        makeGame({ id: 'g1', name: 'Genshin Impact', short: 'Genshin' }),
        makeGame({ id: 'g2', name: 'Star Rail', short: 'HSR', sort: 1 }),
      ],
      resources: [
        makeResource({ id: 'r1', name: 'Original Resin' }),
        makeResource({ id: 'r2', gameId: 'g2', name: 'Trailblaze Power', cap: 240, regenMinutes: 6 }),
      ],
      snapshots: [
        makeSnapshot({ id: 's1', resourceId: 'r1', value: 100, takenAt: NOW - 60 * MIN }),
        makeSnapshot({ id: 's2', resourceId: 'r2', value: 239, takenAt: NOW }),
      ],
      tasks: [makeTask({ id: 'd1', gameId: 'g1' })],
    });
    const wrap = buildWrapUp(state, 'g1', NOW - 30 * MIN, NOW, NOW)!;
    expect(wrap.durationMs).toBe(30 * MIN);
    expect(wrap.energy).toMatchObject({ resourceId: 'r1', fresh: false, guessed: true });
    expect(wrap.dailiesLeft.map((item) => item.taskId)).toEqual(['d1']);
    expect(wrap.next).toMatchObject({ gameId: 'g2', line: 'Next: HSR (Trailblaze Power caps)' });
  });
});

describe('parseQuickEntry', () => {
  const state = makeState({
    games: [
      makeGame({ id: 'gi', name: 'Genshin Impact', short: 'Genshin', presetKey: 'genshin', tz: 'Etc/GMT-8' }),
      makeGame({ id: 'zzz', name: 'Zenless Zone Zero', short: 'ZZZ', presetKey: 'zzz', tz: 'Etc/GMT-8' }),
      makeGame({ id: 'hsr', name: 'Honkai: Star Rail', short: 'HSR', presetKey: 'hsr', tz: 'Etc/GMT-8' }),
    ],
    resources: [
      makeResource({ id: 'resin', gameId: 'gi', name: 'Original Resin' }),
      makeResource({ id: 'battery', gameId: 'zzz', name: 'Battery Charge', cap: 240 }),
    ],
  });

  it('sets energy', () => {
    expect(parseQuickEntry('Genshin resin 140', state, NOW, 'UTC')).toEqual({
      kind: 'action',
      gameId: 'gi',
      action: { kind: 'energy.set', resourceId: 'resin', value: 140 },
      label: 'Set Genshin Original Resin to 140/200',
    });
  });

  it('spends energy with a stable op id', () => {
    const entry = parseQuickEntry('ZZZ spend 60', state, NOW, 'UTC');
    expect(entry).toMatchObject({
      kind: 'action',
      action: { kind: 'energy.spend', resourceId: 'battery', amount: 60, opId: `quick:zzz:${NOW}` },
    });
  });

  it('drafts an event on the server clock with the local time beside it', () => {
    // Sunday 6 Dec 2026 20:00 at UTC+8; the next Tuesday 18:00 server is 8 Dec 10:00 UTC.
    const entry = parseQuickEntry('HSR banner ends Tue 18:00', state, NOW, 'UTC');
    expect(entry).toMatchObject({
      kind: 'event',
      gameId: 'hsr',
      draft: { name: 'Banner', type: 'banner', end: Date.parse('2026-12-08T10:00:00Z') },
      serverTime: 'Tue 8 Dec 18:00 server',
      localTime: 'Tue 8 Dec 10:00 your time',
    });
  });

  it('returns null for anything else', () => {
    expect(parseQuickEntry('Genshin', state, NOW, 'UTC')).toBeNull();
    expect(parseQuickEntry('Unknown resin 1', state, NOW, 'UTC')).toBeNull();
    expect(parseQuickEntry('HSR legend ends whenever', state, NOW, 'UTC')).toBeNull();
  });
});

describe('activePassiveBonuses', () => {
  it('lists passive feed events running now, read under their renamed key', () => {
    const events = [
      makeEvent({
        id: 'ley',
        name: 'Ley Line Overflow',
        type: 'event',
        sourceKey: 'g:old',
        start: NOW - HOUR,
        end: NOW + HOUR,
      }),
      makeEvent({ id: 'over', name: 'Ended', type: 'event', sourceKey: 'g:ley2', start: NOW - 2 * HOUR, end: NOW - 1 }),
      makeEvent({
        id: 'normal',
        name: 'Normal',
        type: 'event',
        sourceKey: 'g:normal',
        start: NOW - HOUR,
        end: NOW + HOUR,
      }),
    ];
    const feed = {
      events: [
        { sourceKey: 'g:ley', passive: true },
        { sourceKey: 'g:ley2', passive: true },
        { sourceKey: 'g:normal' },
      ],
      renamed: { 'g:old': 'g:ley' },
    };
    expect(activePassiveBonuses(events, feed, NOW).map((item) => item.eventId)).toEqual(['ley']);
  });
});
