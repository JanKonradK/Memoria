import { registerPlugin } from '@capacitor/core';
import {
  ACTION_SPECS,
  AppActionSchema,
  applyAction,
  buildUrgencyContext,
  gameGlance,
  presetForGame,
  nextDailyReset,
  urgencyOrder,
  type AppState,
  type Game,
} from '@memoria/shared';
import { logoRing } from './game-logo-colors';
import { isNativeApp } from './native';
import { routeFromUrl, tabForRoute } from './routes';
import { useApp } from './store';
import { useUI } from './ui-store';
import { uid } from './util';
import { goToToday, openGame } from './workspace-navigation';

const HomeWidget = registerPlugin<{
  update(options: { snapshot: string }): Promise<void>;
  takeQueue(): Promise<{ queue: string }>;
  placedGames?(): Promise<{ ids?: string[] }>;
}>('HomeWidget');

/** A widget tap waiting for the app: `{ id, kind, args, ts }`, or a legacy `{ gameId, at }` tick. */
type WidgetQueueEntry = { id?: unknown; kind?: unknown; args?: unknown; ts?: unknown; gameId?: unknown; at?: unknown };

/** The widget's own act: every tickable daily of one game, as pressing the ring does. */
const DAILIES_DONE = 'dailies.complete';

/**
 * Taps queued on the home screen widgets, applied once the saved data is in.
 * "Dailies done" (and the `{ gameId, at }` ticks older builds queued) completes
 * a game's dailies, unless the tap was before the game's latest daily reset: it
 * belonged to a day that is over. Any shared action (shared/src/actions.ts)
 * goes through the same handlers as the app, once per queue entry. Returns what
 * was applied: game ids for dailies, entry ids for actions.
 */
export function applyWidgetActions(raw: string, now: number): string[] {
  let queue: unknown;
  try {
    queue = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(queue)) return [];
  const applied: string[] = [];
  for (const item of queue as WidgetQueueEntry[]) {
    if (!item || typeof item !== 'object') continue;
    const legacy = typeof item.gameId === 'string';
    const kind = legacy ? DAILIES_DONE : item.kind;
    const args = (legacy ? { gameId: item.gameId } : item.args) as Record<string, unknown> | null;
    const at = legacy ? item.at : item.ts;
    if (typeof at !== 'number' || at > now || !args || typeof args !== 'object') continue;
    if (kind === DAILIES_DONE) {
      const { state, completeDailies } = useApp.getState();
      const game = state.games.find((candidate) => candidate.id === args.gameId && !candidate.deleted);
      if (!game || applied.includes(game.id) || nextDailyReset(game, at) !== nextDailyReset(game, now)) continue;
      completeDailies(game.id);
      applied.push(game.id);
      continue;
    }
    const id = typeof item.id === 'string' ? item.id : null;
    const parsed = AppActionSchema.safeParse({ ...args, kind });
    if (!id || applied.includes(id) || !parsed.success) continue;
    const action = parsed.data;
    useApp
      .getState()
      .batch(
        (state) => applyAction(state, action, { via: 'widget', now, makeId: uid }).state,
        ACTION_SPECS[action.kind].label,
      );
    applied.push(id);
  }
  return applied;
}

/** The name older callers use. */
export const applyWidgetTicks = applyWidgetActions;

async function takeWidgetTicks() {
  const { queue } = await HomeWidget.takeQueue();
  const run = () => applyWidgetActions(queue, Date.now());
  if (useApp.getState().loaded) return void run();
  const stop = useApp.subscribe((next) => {
    if (!next.loaded) return;
    stop();
    run();
  });
}

/**
 * Every active game, up to this many: the Glance widget draws the first eight
 * (four rows of two), and a single-game widget can be set to any of them.
 */
const ROWS = 24;
/** Coin images are drawn at this many pixels square. */
const COIN_PX = 112;

/**
 * What the Android home screen widgets draw: active games, most urgent first,
 * each with its logo, account, main energy meter and daily progress. The widgets
 * move energy forward by the clock and empty the dailies ring at reset.
 */
export function widgetSnapshot(state: AppState, now: number, includeIds: readonly string[] = []) {
  const context = buildUrgencyContext(state, now);
  const ordered = urgencyOrder(state, now, context).filter((entry) => !entry.game.paused);
  const top = ordered.slice(0, ROWS);
  const seen = new Set(top.map((entry) => entry.game.id));
  const extras = ordered.slice(ROWS).filter((entry) => includeIds.includes(entry.game.id) && !seen.has(entry.game.id));
  const rows = [...top, ...extras].map(({ game }) => {
    const dailies = (context.checklistByGame.get(game.id) ?? []).filter((item) => item.cadence === 'daily');
    return {
      id: game.id,
      logoKey: coinKey(game),
      /** The name the single-game widget's picker lists. */
      name: game.accountLabel ? `${game.name} (${game.accountLabel})` : game.name,
      label: game.accountLabel || game.short,
      ring: logoRing(game)[0],
      meter: gameGlance(state, game, now, context).energy[0] ?? null,
      dailyDone: dailies.filter((item) => item.done).length,
      dailyTotal: dailies.length,
      /** When the current dailies reset; the widget treats them as undone after it. */
      dailyResetAt: dailies.length ? Math.min(...dailies.map((item) => item.resetAt)) : null,
    };
  });
  return { generatedAt: now, rows };
}

/** The coin as the app draws it for this game, as a cache key. */
function coinKey(game: Game): string {
  return `${game.presetKey ?? game.id}:${game.short}:${game.name}`;
}

const coins = new Map<string, string>();

/** The game's coin as the app draws it: its name on a dark disc, as a PNG without the data URL prefix. */
async function coinImage(game: Game): Promise<string> {
  const key = coinKey(game);
  const cached = coins.get(key);
  if (cached) return cached;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = COIN_PX;
  const draw = canvas.getContext('2d');
  if (!draw) return '';
  const half = COIN_PX / 2;
  draw.fillStyle = '#16171b';
  draw.beginPath();
  draw.arc(half, half, half, 0, Math.PI * 2);
  draw.fill();
  draw.fillStyle = '#f4f4f6';
  const [{ LOGO_ART }, { LOGO_FRONTS }] = await Promise.all([import('./game-logo-art'), import('./game-logo-fronts')]);
  // Games added before presets were linked still match theirs by name.
  const artKey = game.presetKey ?? presetForGame(game)?.key;
  const art = artKey ? LOGO_ART[artKey] : undefined;
  if (art) {
    // The artwork's coin is the disc at 116..908 in its 1024 box.
    draw.scale(COIN_PX / 792, COIN_PX / 792);
    draw.translate(-116, -116);
    draw.fill(new Path2D(LOGO_FRONTS[artKey!] ?? art.back));
  } else {
    const text = game.short;
    draw.font = `bold ${Math.round(COIN_PX * 0.3)}px sans-serif`;
    draw.textAlign = 'center';
    draw.textBaseline = 'middle';
    const width = draw.measureText(text).width;
    if (width > COIN_PX * 0.8) draw.font = `bold ${Math.floor((COIN_PX * 0.3 * COIN_PX * 0.8) / width)}px sans-serif`;
    draw.fillText(text, half, half);
  }
  const png = canvas.toDataURL('image/png').replace(/^data:image\/png;base64,/, '');
  coins.set(key, png);
  return png;
}

async function pushSnapshot() {
  const state = useApp.getState().state;
  const placed =
    (await HomeWidget.placedGames?.()
      .then((result) => (Array.isArray(result?.ids) ? result.ids : []))
      .catch(() => [])) ?? [];
  const snapshot = widgetSnapshot(state, Date.now(), placed);
  const rows = await Promise.all(
    snapshot.rows.map(async (row) => {
      const game = state.games.find((item) => item.id === row.id)!;
      return { ...row, logo: await coinImage(game).catch(() => '') };
    }),
  );
  await HomeWidget.update({ snapshot: JSON.stringify({ ...snapshot, rows }) });
}

/**
 * `memoria://game/<id>[/<tab>]` opens that game, `memoria://scan` the camera
 * reader, `memoria://settings[/<section>]`, `memoria://backlog[/<preset>]` and
 * `memoria://calendar[/<view>]` their screens (the old `notes` and Calendar
 * Agenda and Soon links open their Backlog views); anything else opens Today.
 */
export function openFromWidget(url: string) {
  if (!url.startsWith('memoria://')) return;
  const route = routeFromUrl(url);
  if (route.place === 'scan') {
    void import('./connectors').then(({ scanWithCamera }) => scanWithCamera()).catch(() => undefined);
    return;
  }
  if (route.place === 'games') {
    if (route.gameId && useApp.getState().state.games.some((game) => game.id === route.gameId && !game.deleted)) {
      if (route.tab) useUI.getState().setGameTab(route.tab);
      openGame(route.gameId);
      return;
    }
    goToToday();
    return;
  }
  if (route.place === 'settings') {
    if (route.section) {
      useUI.getState().openSettings(route.section);
      return;
    }
  }
  if (route.place === 'backlog') {
    const live =
      route.gameId && useApp.getState().state.games.some((game) => game.id === route.gameId && !game.deleted);
    useUI.getState().openBacklog({ preset: route.preset ?? 'all', ...(live ? { gameId: route.gameId } : {}) });
    return;
  }
  if (route.place === 'calendar' && route.view) useUI.getState().setTimelineView(route.view);
  const tab = tabForRoute(route);
  if (tab === 'today') goToToday();
  else useUI.getState().setTab(tab);
}

export function initHomeWidget(): () => void {
  if (!isNativeApp) return () => undefined;
  let active = true;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const push = () => {
    clearTimeout(timer);
    timer = setTimeout(() => void pushSnapshot().catch(() => undefined), 1500);
  };
  const stopApp = useApp.subscribe((next, prior) => {
    if (next.state !== prior.state) push();
  });
  const resume = () => {
    push();
    if (document.visibilityState === 'visible') void takeWidgetTicks().catch(() => undefined);
  };
  document.addEventListener('visibilitychange', resume);
  resume();
  const listener = import('@capacitor/app').then(async ({ App }) => {
    const launch = await App.getLaunchUrl().catch(() => undefined);
    if (active && launch?.url) openFromWidget(launch.url);
    return App.addListener('appUrlOpen', ({ url }) => {
      if (active) openFromWidget(url);
    });
  });
  return () => {
    active = false;
    clearTimeout(timer);
    stopApp();
    document.removeEventListener('visibilitychange', resume);
    void listener.then((handle) => handle.remove()).catch(() => undefined);
  };
}
