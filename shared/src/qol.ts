import { DateTime } from 'luxon';
import type { AppAction } from './actions';
import { eventStatus } from './actions';
import type { ChecklistItem } from './checklist';
import { checklistFor } from './checklist';
import { latestSnapshots, measuredSnapshot, projectEnergy } from './energy';
import { shortDuration } from './glance';
import type { TodayPlan, TodayStep, TodayStepGroup } from './today-steps';
import type { StoryLeaf } from './tree';
import { effectiveReserveRegenMinutes, effectiveResourceKind } from './tracking';
import type { AppState, Game, GameEvent, Resource, Snapshot } from './types';
import { gameActions, urgencyOrder } from './urgency';

/**
 * Quality-of-life reads over the same state Today draws: whether a game is
 * safe to leave, what a maintenance window costs, a paced or budgeted Today,
 * what to burn before a trip, a session's wrap-up, and the command palette's
 * one-line entries. Pure; nothing here writes.
 */

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
/** Maintenance this close is worth a warning. */
export const MAINTENANCE_HORIZON_MS = 48 * HOUR;
/** A session shorter than this gets no wrap-up. */
export const WRAPUP_MIN_MS = 3 * MINUTE;

// ── Energy loss ───────────────────────────────────────────────────────────

/** The game's first regenerating bar: the one its strip and Today lead with. */
export function primaryRegen(state: Pick<AppState, 'resources'>, gameId: string): Resource | undefined {
  return state.resources
    .filter((res) => res.gameId === gameId && !res.deleted && effectiveResourceKind(res) === 'regen')
    .sort((a, b) => a.sort - b.sort)[0];
}

function regenBars(state: Pick<AppState, 'resources'>, gameId: string): Resource[] {
  return state.resources
    .filter(
      (res) => res.gameId === gameId && !res.deleted && effectiveResourceKind(res) === 'regen' && res.regenMinutes > 0,
    )
    .sort((a, b) => a.sort - b.sort);
}

export interface LossProjection {
  resource: Resource;
  /** When the bar itself caps; `now` when it already is full. */
  capAt: number;
  /** When regen is really lost: the cap, or the reserve's own cap when it banks the overflow. */
  lossAt: number;
  /** The overflow banks into a reserve between `capAt` and `lossAt`. */
  banks: boolean;
}

/** When a bar starts losing regen, accounting for a reserve that banks it; null without a reading. */
export function lossProjection(
  res: Resource,
  snap: Snapshot | undefined,
  game: Game | undefined,
  now: number,
): LossProjection | null {
  const proj = projectEnergy(res, measuredSnapshot(res, snap), now, game);
  if (!proj.hasSnapshot) return null;
  const capAt = proj.isFull ? now : proj.fullAt;
  if (capAt == null) return null;
  if (!(res.reserveCap > 0)) return { resource: res, capAt, lossAt: capAt, banks: false };
  const reserveFull = proj.isFull && proj.reserve != null && proj.reserve >= res.reserveCap;
  const lossAt = reserveFull ? now : Math.max(capAt, proj.reserveFullAt ?? capAt);
  return { resource: res, capAt, lossAt, banks: lossAt > capAt };
}

/** Points to spend at `from` so nothing is lost before `to`; 0 when nothing would be. */
export function spendToAvoidLoss(
  res: Resource,
  snap: Snapshot | undefined,
  game: Game | undefined,
  from: number,
  to: number,
): number {
  if (to <= from || !(res.regenMinutes > 0)) return 0;
  const at = projectEnergy(res, measuredSnapshot(res, snap), from, game);
  if (!at.hasSnapshot) return 0;
  const period = res.regenMinutes * MINUTE;
  const reservePeriod = effectiveReserveRegenMinutes(res) * MINUTE;
  const room =
    Math.max(0, res.cap - at.value) * period +
    (res.reserveCap > 0 && reservePeriod > 0 ? Math.max(0, res.reserveCap - (at.reserve ?? 0)) * reservePeriod : 0);
  const shortfall = to - from - room;
  return shortfall > 0 ? Math.min(at.value, Math.ceil(shortfall / period)) : 0;
}

// ── Maintenance ───────────────────────────────────────────────────────────

export type MaintenanceVerdict =
  | { kind: 'live'; event: GameEvent; endsAt: number }
  | { kind: 'upcoming'; event: GameEvent; startsAt: number; durationMs: number }
  | {
      kind: 'overcap';
      event: GameEvent;
      resourceId: string;
      resourceName: string;
      spendNeeded: number;
      before: number;
      durationMs: number;
    };

/** The game's maintenance running now, or starting within 48 hours, and what it costs the main bar. */
export function maintenanceVerdict(state: AppState, game: Game, now: number): MaintenanceVerdict | null {
  const windows = state.events
    .filter(
      (event) =>
        !event.deleted &&
        event.gameId === game.id &&
        event.type === 'maintenance' &&
        event.end > now &&
        event.start - now <= MAINTENANCE_HORIZON_MS,
    )
    .sort((a, b) => a.start - b.start);
  const maint = windows[0];
  if (!maint) return null;
  if (maint.start <= now) return { kind: 'live', event: maint, endsAt: maint.end };
  const durationMs = maint.end - maint.start;
  const res = primaryRegen(state, game.id);
  if (res) {
    const snap = latestSnapshots(state.snapshots).get(res.id);
    const spendNeeded = spendToAvoidLoss(res, snap, game, maint.start, maint.end);
    if (spendNeeded > 0)
      return {
        kind: 'overcap',
        event: maint,
        resourceId: res.id,
        resourceName: res.name,
        spendNeeded,
        before: maint.start,
        durationMs,
      };
  }
  return { kind: 'upcoming', event: maint, startsAt: maint.start, durationMs };
}

// ── Safe until ────────────────────────────────────────────────────────────

/** A moment as the player reads it: a clock within the day, a weekday further out. */
export function glanceTime(at: number, now: number, zone: string): string {
  const time = DateTime.fromMillis(at, { zone });
  return at - now < DAY ? time.toFormat('HH:mm') : time.toFormat('ccc');
}

export type SafeVerdict =
  | { kind: 'maintenance'; maintenance: MaintenanceVerdict; label: string }
  | { kind: 'safe'; at: number; resourceId: string; banks: boolean; label: string }
  | { kind: 'caps-now'; resourceId: string; label: string }
  | { kind: 'no-reading'; resourceId: string; label: string };

function maintenanceLabel(verdict: MaintenanceVerdict, now: number, zone: string): string {
  switch (verdict.kind) {
    case 'live':
      return `Maintenance · back ${glanceTime(verdict.endsAt, now, zone)}`;
    case 'overcap':
      return `Spend ${verdict.spendNeeded} before maintenance`;
    case 'upcoming':
      return `Maintenance ${glanceTime(verdict.startsAt, now, zone)} · ${shortDuration(verdict.durationMs)}`;
  }
}

/**
 * The one verdict a glance can trust: maintenance first when it is live or
 * would waste energy, otherwise the earliest moment any bar truly loses regen
 * (a reserve that banks the overflow pushes that moment out). Null for a game
 * with no regenerating bar.
 */
export function safeUntilVerdict(state: AppState, game: Game, now: number): SafeVerdict | null {
  const zone = state.settings.localTz;
  const maintenance = maintenanceVerdict(state, game, now);
  if (maintenance && maintenance.kind !== 'upcoming')
    return { kind: 'maintenance', maintenance, label: maintenanceLabel(maintenance, now, zone) };
  const bars = regenBars(state, game.id);
  if (!bars.length) return null;
  const snaps = latestSnapshots(state.snapshots);
  let earliest: LossProjection | null = null;
  for (const res of bars) {
    const loss = lossProjection(res, snaps.get(res.id), game, now);
    if (loss && (!earliest || loss.lossAt < earliest.lossAt)) earliest = loss;
  }
  if (!earliest) return { kind: 'no-reading', resourceId: bars[0]!.id, label: 'No reading' };
  if (earliest.lossAt <= now) return { kind: 'caps-now', resourceId: earliest.resource.id, label: 'Caps now' };
  const when = glanceTime(earliest.lossAt, now, zone);
  return {
    kind: 'safe',
    at: earliest.lossAt,
    resourceId: earliest.resource.id,
    banks: earliest.banks && earliest.capAt <= now + DAY,
    label: earliest.banks && earliest.capAt <= now ? `Banks to reserve until ${when}` : `Safe until ${when}`,
  };
}

/** One line on why the game sits where it does in Today's order. */
export function explainOrder(state: AppState, game: Game, now: number): string {
  if (game.paused) return 'Paused: listed last';
  const next = gameActions(state, game, now)[0];
  if (!next) return 'Nothing due: listed after games with deadlines';
  const left = next.at - now;
  return left <= 0
    ? `${next.label} now: nothing is sooner`
    : `${next.label} in ${shortDuration(left)}: its soonest deadline`;
}

// ── Pace, focus and away ──────────────────────────────────────────────────

export type TodayPace = 'full' | 'balanced' | 'minimum' | 'focus';
export const TODAY_PACES: readonly TodayPace[] = ['full', 'balanced', 'minimum', 'focus'];
export interface AwayWindow {
  until: number;
  startedAt: number;
}

export interface TodayMode {
  pace: TodayPace;
  focusGameId?: string | null;
  awayUntil?: number | null;
}

function keepBalanced(step: TodayStep, now: number): boolean {
  if (step.actBy - now <= 2 * HOUR) return true;
  if (step.kind === 'energy') return true;
  if (step.kind === 'task') return step.item.core || step.item.cadence === 'daily';
  return step.at - now <= 48 * HOUR;
}

function keepMinimum(step: TodayStep, now: number): boolean {
  if (step.kind === 'energy') return step.full || step.at - now <= 4 * HOUR;
  if (step.kind === 'task') return step.item.core && step.item.cadence === 'daily';
  return step.at - now <= DAY;
}

/**
 * Today narrowed to a pace, at selection time; the plan itself is untouched.
 * `full` is the plan as it is. Away (until a moment still ahead) reads as the
 * minimum: only what would be lost.
 */
export function filterTodayPlanByMode(
  plan: TodayPlan,
  mode: TodayMode,
  state: Pick<AppState, 'games'>,
  now: number,
): TodayPlan {
  const away = mode.awayUntil != null && mode.awayUntil > now;
  const pace: TodayPace = away && (mode.pace === 'full' || mode.pace === 'balanced') ? 'minimum' : mode.pace;
  const focus =
    pace === 'focus' && mode.focusGameId && state.games.some((game) => game.id === mode.focusGameId && !game.deleted)
      ? mode.focusGameId
      : null;
  if (pace === 'full' || (pace === 'focus' && !focus)) return plan;
  return keepPlanSteps(
    plan,
    (step) => (focus ? step.gameId === focus : pace === 'balanced' ? keepBalanced(step, now) : keepMinimum(step, now)),
    focus,
  );
}

/** The plan with only the steps `keep` accepts, its counts redone; with `focusGameId`, its other lists too. */
export function keepPlanSteps(
  plan: TodayPlan,
  keep: (step: TodayStep) => boolean,
  focusGameId: string | null = null,
): TodayPlan {
  const focus = focusGameId;
  const groups: TodayStepGroup[] = [];
  for (const group of plan.groups) {
    const steps = group.steps.filter(keep);
    if (!steps.length) continue;
    groups.push({ ...group, steps, gameIds: [...new Set(steps.map((step) => step.gameId))] });
  }
  const done = plan.done.filter(keep);
  const open = groups.reduce((sum, group) => sum + group.steps.length, 0);
  const inGame = <T extends { gameId: string }>(items: T[]) =>
    focus ? items.filter((item) => item.gameId === focus) : items;
  return {
    ...plan,
    groups,
    done,
    week: inGame(plan.week),
    otherBars: inGame(plan.otherBars),
    marks: focus
      ? plan.marks
          .map((item) => ({ ...item, gameIds: item.gameIds.filter((id) => id === focus) }))
          .filter((item) => item.gameIds.length)
      : plan.marks,
    open,
    total: open + done.length,
  };
}

// ── Away: what to burn first ──────────────────────────────────────────────

export interface BurnEnergy {
  gameId: string;
  resourceId: string;
  name: string;
  capAt: number;
  spendNeeded: number;
}
export interface BurnEvent {
  gameId: string;
  eventId: string;
  name: string;
  end: number;
}

/** Before a trip: bars that cap (and lose regen) before `until`, and unfinished events that end by then. */
export function preTripBurnList(
  state: AppState,
  now: number,
  until: number,
): { energy: BurnEnergy[]; events: BurnEvent[] } {
  const games = state.games.filter((game) => !game.deleted && !game.paused);
  const snaps = latestSnapshots(state.snapshots);
  const energy: BurnEnergy[] = [];
  for (const game of games) {
    for (const res of regenBars(state, game.id)) {
      const loss = lossProjection(res, snaps.get(res.id), game, now);
      if (!loss || loss.lossAt >= until) continue;
      energy.push({
        gameId: game.id,
        resourceId: res.id,
        name: res.name,
        capAt: loss.capAt,
        spendNeeded: spendToAvoidLoss(res, snaps.get(res.id), game, now, until),
      });
    }
  }
  const live = new Set(games.map((game) => game.id));
  const events = state.events
    .filter(
      (event) =>
        !event.deleted &&
        live.has(event.gameId) &&
        (event.type === 'event' || event.type === 'custom') &&
        event.start <= until &&
        event.end > now &&
        event.end <= until &&
        eventStatus(state, event) !== 'done',
    )
    .sort((a, b) => a.end - b.end || a.name.localeCompare(b.name))
    .map((event) => ({ gameId: event.gameId, eventId: event.id, name: event.name, end: event.end }));
  return { energy: energy.sort((a, b) => a.capAt - b.capAt), events };
}

// ── Next-N budget ─────────────────────────────────────────────────────────

export type Effort = 'xs' | 's' | 'm' | 'l';
export const EFFORT_MINUTES: Readonly<Record<Effort, number>> = { xs: 2, s: 5, m: 15, l: 30 };
export type BudgetMinutes = 5 | 15 | 30;
export const BUDGET_MINUTES: readonly BudgetMinutes[] = [5, 15, 30];

/** A coarse guess at how long a step takes: a tick is quick, a bar or an event is a run. */
export function stepEffort(step: TodayStep): Effort {
  if (step.kind === 'task') return step.item.mode === 'check' ? 'xs' : 's';
  return 'm';
}

/**
 * The most urgent open steps that fit in `budgetMinutes`, then the next story
 * part if there is still room. Steps that do not fit are skipped, not cut.
 */
export function selectNextNBudget(
  plan: TodayPlan,
  storyLeaves: readonly StoryLeaf[],
  budgetMinutes: number,
): { steps: TodayStep[]; storyLeaves: StoryLeaf[]; totalMinutes: number; remainingCount: number } {
  const open = plan.groups.flatMap((group) => group.steps).filter((step) => !step.done);
  const steps: TodayStep[] = [];
  let total = 0;
  for (const step of open) {
    const cost = EFFORT_MINUTES[stepEffort(step)];
    if (total + cost > budgetMinutes) continue;
    steps.push(step);
    total += cost;
  }
  const leaves: StoryLeaf[] = [];
  const leaf = storyLeaves[0];
  if (leaf && total + EFFORT_MINUTES.l <= budgetMinutes) {
    leaves.push(leaf);
    total += EFFORT_MINUTES.l;
  }
  return { steps, storyLeaves: leaves, totalMinutes: total, remainingCount: open.length - steps.length };
}

// ── Wrap-up ───────────────────────────────────────────────────────────────

export interface WrapUp {
  gameId: string;
  gameName: string;
  durationMs: number;
  energy: {
    resourceId: string;
    name: string;
    value: number;
    cap: number;
    /** Read during the session (here or on a synced device). */
    fresh: boolean;
    /** No reading since the session began: the value is projected. */
    guessed: boolean;
  } | null;
  dailiesLeft: ChecklistItem[];
  next: { gameId: string; gameName: string; reason: string; line: string } | null;
}

/** What a session of at least three minutes leaves behind, and the one game to look at next. */
export function buildWrapUp(
  state: AppState,
  gameId: string,
  startedAt: number,
  endedAt: number,
  now: number,
): WrapUp | null {
  const game = state.games.find((item) => item.id === gameId && !item.deleted);
  if (!game || endedAt - startedAt < WRAPUP_MIN_MS) return null;
  const res = primaryRegen(state, gameId);
  let energy: WrapUp['energy'] = null;
  if (res) {
    const snap = latestSnapshots(state.snapshots).get(res.id);
    const measured = measuredSnapshot(res, snap);
    const fresh = measured != null && measured.takenAt >= startedAt;
    const proj = projectEnergy(res, measured, now, game);
    energy = { resourceId: res.id, name: res.name, value: proj.value, cap: res.cap, fresh, guessed: !fresh };
  }
  const dailiesLeft = checklistFor(state, game, now).filter((item) => item.cadence === 'daily' && !item.done);
  const after = urgencyOrder(state, now).find((entry) => entry.game.id !== gameId && !entry.game.paused && entry.next);
  const next = after?.next
    ? {
        gameId: after.game.id,
        gameName: after.game.name,
        reason: after.next.label,
        line: `Next: ${after.game.short || after.game.name} (${after.next.label})`,
      }
    : null;
  return { gameId, gameName: game.name, durationMs: endedAt - startedAt, energy, dailiesLeft, next };
}

// ── Quick entry ───────────────────────────────────────────────────────────

export type QuickEntry =
  | { kind: 'action'; gameId: string; action: AppAction; label: string }
  | {
      kind: 'event';
      gameId: string;
      draft: { name: string; type: 'event' | 'banner'; end: number };
      label: string;
      /** The end as the server states it, and as the player's clock reads it. */
      serverTime: string;
      localTime: string;
    };

const WEEKDAY_NUMBERS: Record<string, number> = {
  mon: 1,
  tue: 2,
  wed: 3,
  thu: 4,
  fri: 5,
  sat: 6,
  sun: 7,
};
const RESOURCE_WORDS: Record<string, string[]> = {
  resin: ['resin'],
  tp: ['trailblaze power', 'power'],
  power: ['trailblaze power', 'power'],
  battery: ['battery', 'charge'],
  waveplates: ['waveplate'],
  stamina: ['stamina', 'sanity'],
};

const fold = (value: string) =>
  value
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase()
    .trim();

/** The game a sentence starts with: its short name, name or preset; the longest match wins. */
function leadingGame(text: string, games: readonly Game[]): { game: Game; rest: string } | null {
  let best: { game: Game; length: number } | null = null;
  for (const game of games) {
    if (game.deleted) continue;
    for (const key of [game.short, game.name, game.presetKey ?? '']) {
      const word = fold(key);
      if (!word || !(text === word || text.startsWith(`${word} `))) continue;
      if (!best || word.length > best.length) best = { game, length: word.length };
    }
  }
  return best ? { game: best.game, rest: text.slice(best.length).trim() } : null;
}

function resourceFor(state: Pick<AppState, 'resources'>, game: Game, word: string | undefined): Resource | undefined {
  const bars = state.resources
    .filter((res) => res.gameId === game.id && !res.deleted && effectiveResourceKind(res) === 'regen')
    .sort((a, b) => a.sort - b.sort);
  if (!word) return bars[0];
  const wanted = RESOURCE_WORDS[word] ?? [word];
  return bars.find((res) => wanted.some((name) => fold(res.name).includes(name)));
}

/** The next moment, in `zone`, matching "Tue 18:00", "18:00" or "12-24 18:00", strictly after `now`. */
function nextServerTime(phrase: string, zone: string, now: number): DateTime | null {
  const match = /^(?:(mon|tue|wed|thu|fri|sat|sun)[a-z]*\s+|(\d{1,2})[-/.](\d{1,2})\s+)?(\d{1,2})(?::(\d{2}))?$/.exec(
    phrase,
  );
  if (!match) return null;
  const [, weekday, month, day, hourText, minuteText] = match;
  const hour = Number(hourText);
  const minute = Number(minuteText ?? 0);
  if (hour > 23 || minute > 59) return null;
  const base = DateTime.fromMillis(now, { zone });
  if (!base.isValid) return null;
  if (month && day) {
    let at = base.set({ month: Number(month), day: Number(day), hour, minute, second: 0, millisecond: 0 });
    if (!at.isValid) return null;
    if (at.toMillis() <= now) at = at.plus({ years: 1 });
    return at;
  }
  let at = base.set({ hour, minute, second: 0, millisecond: 0 });
  if (weekday) {
    const target = WEEKDAY_NUMBERS[weekday]!;
    at = at.plus({ days: (target - at.weekday + 7) % 7 });
    if (at.toMillis() <= now) at = at.plus({ days: 7 });
  } else if (at.toMillis() <= now) at = at.plus({ days: 1 });
  return at;
}

/**
 * One sentence typed into the command palette, as what it would do:
 * "Genshin resin 140" sets the bar, "ZZZ spend 60" spends from it, and
 * "HSR banner ends Tue 18:00" drafts an event ending then on the game's server
 * clock, with the local time beside it. Null when the sentence says none of these.
 */
export function parseQuickEntry(
  input: string,
  state: Pick<AppState, 'games' | 'resources'>,
  now: number,
  localTz: string,
): QuickEntry | null {
  const text = fold(input).replace(/\s+/g, ' ');
  const lead = leadingGame(text, state.games);
  if (!lead || !lead.rest) return null;
  const { game, rest } = lead;
  const name = game.short || game.name;

  const spend = /^(?:spend|use|-)\s*(?:([a-z][a-z ]*?)\s+)?(\d{1,5})$/.exec(rest);
  if (spend) {
    const res = resourceFor(state, game, spend[1]?.trim());
    const amount = Number(spend[2]);
    if (!res || !(amount > 0)) return null;
    return {
      kind: 'action',
      gameId: game.id,
      action: { kind: 'energy.spend', resourceId: res.id, amount, opId: `quick:${game.id}:${now}` },
      label: `Spend ${amount} ${res.name} in ${name}`,
    };
  }

  const set = /^(?:([a-z][a-z ]*?)\s+)?(?:=\s*)?(\d{1,5})(?:\s*\/\s*\d{1,5})?$/.exec(rest);
  if (set) {
    const res = resourceFor(state, game, set[1]?.trim());
    if (!res) return null;
    const value = Math.min(res.cap, Number(set[2]));
    return {
      kind: 'action',
      gameId: game.id,
      action: { kind: 'energy.set', resourceId: res.id, value },
      label: `Set ${name} ${res.name} to ${value}/${res.cap}`,
    };
  }

  const ends = /^(.*?)\s*\bends?\s+(?:on\s+|at\s+)?(.+)$/.exec(rest);
  if (ends) {
    const at = nextServerTime(ends[2]!.trim(), game.tz, now);
    if (!at) return null;
    const what = ends[1]!.trim() || 'event';
    const type = /\bbanners?\b|\bwish\b|\bwarp\b|\bsignal\b|\bconvene\b/.test(what) ? 'banner' : 'event';
    const title = what.charAt(0).toUpperCase() + what.slice(1);
    const local = DateTime.fromMillis(at.toMillis(), { zone: localTz });
    return {
      kind: 'event',
      gameId: game.id,
      draft: { name: title, type, end: at.toMillis() },
      label: `${name} ${title} ends ${at.toFormat('ccc d LLL HH:mm')} server`,
      serverTime: `${at.toFormat('ccc d LLL HH:mm')} server`,
      localTime: `${local.toFormat('ccc d LLL HH:mm')} your time`,
    };
  }
  return null;
}

// ── Active now ────────────────────────────────────────────────────────────

export interface PassiveBonus {
  eventId: string;
  gameId: string;
  title: string;
  start: number;
  end: number;
}

/**
 * Passive bonuses running now (double drops): the feed marks them `passive`.
 * They are read, never ticked, so they are chips, not steps or rows.
 */
export function activePassiveBonuses(
  events: readonly GameEvent[],
  feed: { events: readonly { sourceKey?: string; passive?: boolean }[]; renamed?: Readonly<Record<string, string>> },
  now: number,
): PassiveBonus[] {
  const renamed = feed.renamed ?? {};
  const passive = new Set<string>();
  for (const item of feed.events)
    if (item.passive && item.sourceKey) passive.add(renamed[item.sourceKey] ?? item.sourceKey);
  if (!passive.size) return [];
  return events
    .filter((event) => {
      if (event.deleted || !event.sourceKey || event.start > now || event.end <= now) return false;
      return passive.has(renamed[event.sourceKey] ?? event.sourceKey);
    })
    .sort((a, b) => a.end - b.end || a.name.localeCompare(b.name))
    .map((event) => ({
      eventId: event.id,
      gameId: event.gameId,
      title: event.name,
      start: event.start,
      end: event.end,
    }));
}
