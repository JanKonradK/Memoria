import { flushSync } from 'react-dom';
import { useUI } from './ui-store';
import { arrivePage } from './page-arrival';
import { startViewTransitionOf } from './view-transition';

let morph: ViewTransition | undefined;
let rosterScroll = 0;
let historyReady = false;
/** The entry an unwind is travelling to; its own popstate is ours, not a Back press. */
let ignoringUnwind: { depth: number; timer: ReturnType<typeof setTimeout> } | undefined;

/** How many game entries this one sits above the app's base entry. */
const depthOf = (state: unknown): number => {
  const depth = (state as { memoriaDepth?: unknown } | null)?.memoriaDepth;
  return typeof depth === 'number' && depth > 0 ? depth : 0;
};

/** Browser Back owns the same game-to-Today transition as the rail's Today button and Alt+Left. */
export function initWorkspaceHistory(): () => void {
  historyReady = true;
  const previousScrollRestoration = 'scrollRestoration' in history ? history.scrollRestoration : undefined;
  if (previousScrollRestoration) history.scrollRestoration = 'manual';
  // Focused games are session routes; a reload starts at the overview.
  history.replaceState(
    { ...history.state, memoriaWorkspace: null, memoriaTab: useUI.getState().tab, memoriaDepth: 0 },
    '',
  );
  let restoringOverlay = false;
  const onPopState = (event: PopStateEvent) => {
    if (restoringOverlay) {
      restoringOverlay = false;
      return;
    }
    const route = event.state as { memoriaWorkspace?: string | null; memoriaTab?: string } | null;
    if (!route || !Object.hasOwn(route, 'memoriaWorkspace')) return;
    if (ignoringUnwind && depthOf(route) === ignoringUnwind.depth) {
      // The route already changed before the unwind began; the base entry only learns where it is.
      clearTimeout(ignoringUnwind.timer);
      ignoringUnwind = undefined;
      history.replaceState({ ...history.state, memoriaTab: useUI.getState().tab }, '');
      return;
    }
    const state = useUI.getState();
    // One still playing its exit (Radix marks it closed) is already gone as far as Back is concerned.
    if (
      state.sheet ||
      document.querySelector(
        ':is([role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"]):not([data-state="closed"])',
      )
    ) {
      // Back dismisses the top overlay first. Its Escape handler can refuse
      // dismissal when a draft has unsaved changes; keep the game route either way.
      restoringOverlay = true;
      history.forward();
      document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      return;
    }
    const gameId = typeof route.memoriaWorkspace === 'string' ? route.memoriaWorkspace : null;
    navigateWorkspace(
      gameId,
      state.focusedGameId,
      () => {
        state.setFocusedGameId(gameId);
        state.setTab(gameId === null ? 'today' : 'home');
      },
      true,
    );
  };
  window.addEventListener('popstate', onPopState);
  return () => {
    historyReady = false;
    if (ignoringUnwind) clearTimeout(ignoringUnwind.timer);
    ignoringUnwind = undefined;
    if (previousScrollRestoration) history.scrollRestoration = previousScrollRestoration;
    window.removeEventListener('popstate', onPopState);
  };
}

export function recordWorkspaceHistory(gameId: string): void {
  if (historyReady && history.state?.memoriaWorkspace !== gameId)
    history.pushState(
      // Each game entry counts how far above the base entry it sits, so leaving can unwind every one.
      { ...history.state, memoriaWorkspace: gameId, memoriaTab: 'home', memoriaDepth: depthOf(history.state) + 1 },
      '',
    );
}

/**
 * Steps history back to the base entry after the route has already changed,
 * so Back and a reload never land on a game that was left. Its own popstate
 * is ignored; a lost one stops being waited for.
 */
function unwindToBase(): void {
  const depth = historyReady ? depthOf(history.state) : 0;
  if (depth === 0) return;
  if (ignoringUnwind) clearTimeout(ignoringUnwind.timer);
  const timer = setTimeout(() => {
    if (ignoringUnwind?.timer === timer) ignoringUnwind = undefined;
  }, 300);
  ignoringUnwind = { depth: 0, timer };
  history.go(-depth);
}

/**
 * Today, at once, from anywhere: the rail's Today and Alt+1. Never a Back step
 * (which could land on an earlier game) and never a morph: the route changes
 * in this call, the drawer and the dock's shelf close, and pressing Today on
 * Today returns to its top.
 */
export function goToToday(): void {
  arrivePage(null, 0);
  morph?.skipTransition();
  morph = undefined;
  document.documentElement.style.viewTransitionName = '';
  const ui = useUI.getState();
  const previousGameId = ui.tab === 'home' ? ui.focusedGameId : null;
  const already = ui.tab === 'today' && ui.focusedGameId === null;
  flushSync(() => {
    if (ui.drawerOpen) ui.closeDrawer();
    if (ui.shelfOpen) ui.setShelfOpen(false);
    ui.setFocusedGameId(null);
    if (ui.tab !== 'today') ui.setTab('today');
  });
  unwindToBase();
  if (already) {
    window.scrollTo({ top: 0, behavior: 'instant' });
  } else if (previousGameId) {
    window.scrollTo({ top: rosterScroll, behavior: 'instant' });
    const row = document.querySelector<HTMLElement>(`[data-roster-game="${CSS.escape(previousGameId)}"]`);
    row?.focus({ preventScroll: true });
  }
}

/** Leave a game's page for Today. */
export function closeWorkspace(): void {
  const ui = useUI.getState();
  navigateWorkspace(null, ui.focusedGameId, () => {
    ui.setFocusedGameId(null);
    if (ui.tab === 'home') ui.setTab('today');
  });
}

/** Open one game's full page from anywhere in the app. */
export function openGame(gameId: string): void {
  const ui = useUI.getState();
  navigateWorkspace(gameId, null, () => {
    ui.setFocusedGameId(gameId);
    ui.setTab('home');
  });
}

/** Open a workspace without capturing and resizing the whole page. */
export function navigateWorkspace(
  gameId: string | null,
  previousId: string | null,
  update: () => void,
  fromHistory = false,
): void {
  // A page still arriving settles first, so nothing is captured mid-fade.
  arrivePage(null, 0);
  morph?.skipTransition();
  morph = undefined;
  document.documentElement.style.viewTransitionName = '';
  const id = gameId ?? previousId;
  const findRow = () => (id ? document.querySelector<HTMLElement>(`[data-roster-game="${CSS.escape(id)}"]`) : null);
  const row = findRow();
  const originalFocus = document.activeElement;
  const fromRoster = gameId !== null && previousId === null && row !== null;
  const toRoster = gameId === null && previousId !== null && !!document.querySelector('.focus-workspace');
  if (fromRoster) {
    if (historyReady && !fromHistory)
      history.replaceState({ ...history.state, memoriaTab: useUI.getState().tab, memoriaWorkspace: null }, '');
    rosterScroll = window.scrollY;
  }
  if (toRoster && document.activeElement instanceof HTMLElement) document.activeElement.blur();
  if (toRoster && historyReady && !fromHistory && history.state?.memoriaWorkspace === previousId) {
    // One Back is Today only when Today's list lies directly below this game;
    // its popstate plays the logo morph. A game opened over another would
    // step back onto that game, so leaving lands at once and unwinds them all.
    if (depthOf(history.state) <= 1) {
      history.back();
      return;
    }
    arrive(update, true, findRow, originalFocus, window.matchMedia('(prefers-reduced-motion: reduce)').matches);
    unwindToBase();
    return;
  }

  // Clearing a filter on Calendar or Settings is not a roster navigation, nor is
  // a game opened from the rail while Today's list is not on screen. A game
  // still arrives at its heading, from the top, like every other way in.
  if (!fromRoster && !toRoster) {
    const before = useUI.getState();
    const switching = gameId !== null && (before.tab !== 'home' || before.focusedGameId !== gameId);
    flushSync(update);
    if (switching) {
      // A new route restores its own scroll; one game's page replacing another starts at the top.
      if (before.tab === 'home') {
        window.scrollTo({ top: 0, behavior: 'instant' });
        // One game to the next settles in rather than snapping: a fade in
        // place under the bar, which already names the new game.
        arrivePage(document.querySelector('.page-enter'), 0);
      }
      focusHeading(originalFocus);
    }
    return;
  }
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  const commit = () => arrive(update, toRoster, findRow, originalFocus, reducedMotion);
  if (reducedMotion || typeof document.startViewTransition !== 'function') {
    commit();
    return;
  }
  // The game's logo travels between its row and its page heading, so the eye
  // keeps hold of which game opened. Everything else arrives as before. The
  // root is never captured: the page stays live, so the morph costs one
  // logo's snapshot and never stands between a click and the page.
  const logoIn = (scope: Element | null) => scope?.querySelector<HTMLElement>('[data-game-logo]') ?? null;
  const source = logoIn(toRoster ? document.querySelector('.focus-workspace') : row);
  if (source) source.style.viewTransitionName = 'game-logo';
  document.documentElement.style.viewTransitionName = 'none';
  let landed: HTMLElement | null = null;
  let transition: ViewTransition;
  try {
    // Defined: startViewTransition was checked for above.
    transition = startViewTransitionOf('game-logo', () => {
      if (source) source.style.viewTransitionName = '';
      commit();
      landed = logoIn(toRoster ? findRow() : document.querySelector('.focus-workspace'));
      if (landed) landed.style.viewTransitionName = 'game-logo';
    })!;
  } catch (error) {
    if (source) source.style.viewTransitionName = '';
    document.documentElement.style.viewTransitionName = '';
    throw error;
  }
  morph = transition;
  void transition.finished
    .catch(() => undefined)
    .finally(() => {
      if (landed) landed.style.viewTransitionName = '';
      if (morph === transition) {
        document.documentElement.style.viewTransitionName = '';
        morph = undefined;
      }
    });
}

/**
 * Arrival on a game's page focuses its heading, unless the player has already
 * moved focus elsewhere. The page can be a lazy chunk still on its way, so a
 * missing heading is looked for again over the next few frames.
 */
function focusHeading(originalFocus: Element | null, tries = 10): void {
  if (document.activeElement !== originalFocus && document.activeElement !== document.body) return;
  const heading = document.querySelector<HTMLElement>('.focus-workspace h1');
  if (heading) heading.focus({ preventScroll: true });
  else if (tries > 0) requestAnimationFrame(() => focusHeading(originalFocus, tries - 1));
}

/** Commits the route change, then puts scroll, focus and the content's arrival where the new page needs them. */
function arrive(
  update: () => void,
  toRoster: boolean,
  findRow: () => HTMLElement | null,
  originalFocus: Element | null,
  reducedMotion: boolean,
): void {
  flushSync(update);
  const restoreFocus = document.activeElement === originalFocus || document.activeElement === document.body;
  if (toRoster) {
    window.scrollTo({ top: rosterScroll, behavior: 'instant' });
    if (restoreFocus) {
      // Back on the game's own row; without one (a narrow list, a deleted game) on the rail's Today.
      const target =
        findRow() ?? document.querySelector<HTMLElement>('nav[aria-label="Primary"] button[aria-current="page"]');
      target?.focus({ preventScroll: true });
    }
  } else {
    window.scrollTo({ top: 0, behavior: 'instant' });
    if (restoreFocus) focusHeading(document.activeElement);
  }

  if (reducedMotion) return;
  // A short directional arrival explains forward/back navigation: into a
  // game, back to the list. Only what is under the page bar moves; the bar
  // and the fixed rail never enter a snapshot or layer.
  arrivePage(document.querySelector('.page-enter'), toRoster ? -1 : 1);
}
