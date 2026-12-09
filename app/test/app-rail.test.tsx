import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ReactElement } from 'react';
import { AppRail } from '../src/components/shell/AppRail';
import { railCountdown } from '../src/components/shell/rail-countdown';
import { TooltipProvider } from '../src/components/ui';
import { emptyState } from '@memoria/shared';
import { useApp } from '../src/store';
import { makeGame } from '../../shared/test/helpers';
import { useUI } from '../src/ui-store';
import { closeWorkspace, initWorkspaceHistory, recordWorkspaceHistory } from '../src/workspace-navigation';
import { serverRegionLabel } from '../src/server-region';
import { syncNow } from '../src/sync';
import { cloudSyncNow } from '../src/cloud-sync';
import { syncLanNow, useLanSync } from '../src/lan-sync';

vi.mock('../src/sync', () => ({ syncNow: vi.fn().mockResolvedValue(undefined) }));
vi.mock('../src/cloud-sync', () => ({ cloudSyncNow: vi.fn().mockResolvedValue(undefined) }));
vi.mock('../src/lan-sync', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../src/lan-sync')>()),
  syncLanNow: vi.fn().mockResolvedValue(undefined),
}));

const originalLoad = useApp.getState().load;

beforeEach(() => {
  vi.clearAllMocks();
  useApp.setState({
    loaded: true,
    loadError: '',
    saveError: '',
    syncStatus: 'idle',
    cloudStatus: 'off',
    load: vi.fn().mockResolvedValue(undefined),
  });
  useLanSync.setState({ status: 'off', error: '' });
  useUI.setState({ tab: 'today', focusedGameId: null, sheet: null });
});

afterEach(() => useApp.setState({ load: originalLoad, state: emptyState() }));

const renderRail = (node: ReactElement = <AppRail />) => render(<TooltipProvider>{node}</TooltipProvider>);

it('runs Today, Backlog, Calendar, Games, then the games, ends with Settings, and adds a game from the rail', () => {
  useUI.setState({ tab: 'today' });
  renderRail();
  const nav = screen.getByRole('navigation', { name: 'Primary' });
  const names = within(nav)
    .getAllByRole('button')
    .map((button) => button.getAttribute('aria-label') ?? button.textContent);
  // A wide screen (the test's): Today leads, Games comes last so its list opens beneath it.
  expect(names.slice(0, 4)).toEqual(['Today', 'Backlog', 'Calendar', 'Games']);
  expect(within(nav).queryByRole('button', { name: 'Notes' })).toBeNull();
  expect(names.at(-1)).toBe('Settings');
  expect(names).toContain('Add game');
  // Pulls and Quests live inside each game now.
  expect(within(nav).queryByRole('button', { name: 'Pulls' })).toBeNull();
  fireEvent.click(within(nav).getByRole('button', { name: 'Calendar' }));
  expect(useUI.getState().tab).toBe('timeline');
  useUI.setState({ backlogPreset: 'deadline' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Backlog' }));
  expect(useUI.getState()).toMatchObject({ tab: 'backlog', backlogPreset: 'all' });
  fireEvent.click(within(nav).getByRole('button', { name: 'Settings' }));
  expect(useUI.getState().tab).toBe('settings');
  fireEvent.click(within(nav).getByRole('button', { name: 'Add game' }));
  expect(useUI.getState().sheet).toEqual({ kind: 'addGame' });
});

it('shows phone sync status even without a desktop launcher in this window', () => {
  useLanSync.setState({ status: 'ok' });
  renderRail();
  expect(screen.getByRole('status')).toHaveTextContent('Synced');
});

it('shows a connection error ahead of another successful connection', () => {
  useApp.setState({ syncStatus: 'ok', cloudStatus: 'needs-permission', cloudError: 'Reconnect the sync file.' });
  renderRail();
  expect(screen.getByRole('button', { name: 'Sync needs attention: Reconnect the sync file.' })).toBeInTheDocument();
});

it('refreshes connected devices after local loading', async () => {
  let finishLoad!: () => void;
  useApp.setState({
    load: vi.fn(
      () =>
        new Promise<void>((resolve) => {
          finishLoad = resolve;
        }),
    ),
  });
  let finishSync!: () => void;
  vi.mocked(syncLanNow).mockImplementationOnce(
    () =>
      new Promise<void>((resolve) => {
        finishSync = resolve;
      }),
  );
  useApp.setState({ syncStatus: 'error' });
  renderRail();
  const refresh = screen.getByRole('button', { name: 'Refresh data' });
  fireEvent.click(refresh);
  expect(refresh).toBeDisabled();
  expect(syncNow).not.toHaveBeenCalled();
  await act(async () => finishLoad());
  expect(syncNow).toHaveBeenCalledOnce();
  expect(cloudSyncNow).toHaveBeenCalledOnce();
  expect(syncLanNow).toHaveBeenCalledOnce();
  expect(refresh).toBeDisabled();
  await act(async () => finishSync());
  expect(refresh).toBeEnabled();
});

it.each(['loadError', 'saveError'] as const)('avoids sync after %s', async (field) => {
  useApp.setState({
    load: vi.fn(async () => {
      useApp.setState({ [field]: 'Storage is unavailable.' });
    }),
    syncStatus: 'error',
  });
  renderRail();
  const refresh = screen.getByRole('button', { name: 'Refresh data' });
  fireEvent.click(refresh);
  await waitFor(() => expect(refresh).toBeEnabled());
  expect(syncNow).not.toHaveBeenCalled();
  expect(cloudSyncNow).not.toHaveBeenCalled();
  expect(syncLanNow).not.toHaveBeenCalled();
});

it('keeps healthy sync and refresh out of sight', () => {
  useApp.setState({ syncStatus: 'ok' });
  renderRail();
  expect(screen.queryByRole('button', { name: 'Refresh data' })).toBeNull();
  expect(screen.queryByText('Sync needs attention')).toBeNull();
  expect(screen.queryByRole('button', { name: /theme/i })).toBeNull();
});

it('marks the open game rather than Today on a game page, and Today returns from it', () => {
  useUI.setState({ tab: 'home', focusedGameId: 'game' });
  renderRail();
  const today = within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' });
  expect(today).not.toHaveAttribute('aria-current');
  fireEvent.click(today);
  expect(useUI.getState().tab).toBe('today');
  expect(useUI.getState().focusedGameId).toBeNull();
});

function withGames() {
  const state = emptyState();
  state.games = [
    makeGame({ id: 'first', name: 'Genshin Impact', accountLabel: 'Main', sort: 0 }),
    makeGame({ id: 'second', name: 'Honkai: Star Rail', sort: 1 }),
  ];
  useApp.setState({ state });
}

it('names each game by its name and account, and keeps the countdown out of the name', () => {
  withGames();
  renderRail();
  const games = within(screen.getByRole('group', { name: 'Games' }));
  const first = games.getByRole('button', { name: 'Genshin Impact, Main' });
  expect(first).toHaveAttribute('aria-keyshortcuts', 'Control+1');
  expect(games.getByRole('button', { name: 'Honkai: Star Rail' })).toHaveAttribute('aria-keyshortcuts', 'Control+2');
});

it('opens the Nth game with Ctrl+N, but not while typing or with a sheet open', () => {
  withGames();
  renderRail();
  fireEvent.keyDown(document, { key: '2', ctrlKey: true });
  expect(useUI.getState()).toMatchObject({ tab: 'home', focusedGameId: 'second' });
  useUI.setState({ tab: 'today', focusedGameId: null });
  const field = document.createElement('input');
  document.body.append(field);
  fireEvent.keyDown(field, { key: '1', ctrlKey: true });
  expect(useUI.getState().tab).toBe('today');
  field.remove();
  useUI.setState({ sheet: { kind: 'addGame' } });
  fireEvent.keyDown(document, { key: '1', ctrlKey: true });
  expect(useUI.getState().tab).toBe('today');
  useUI.setState({ sheet: null });
  // There is no ninth game, and Alt or Shift leave the key alone.
  fireEvent.keyDown(document, { key: '9', ctrlKey: true });
  fireEvent.keyDown(document, { key: '1', ctrlKey: true, shiftKey: true });
  expect(useUI.getState().tab).toBe('today');
});

it('floors rail countdowns like Today and tones them by how soon they come', () => {
  const minute = 60_000;
  expect(railCountdown(59.9 * minute)).toMatchObject({ short: '59m', tone: 'now' });
  expect(railCountdown(119 * minute)).toMatchObject({ short: '1h', long: '1 h 59 min', tone: 'now' });
  expect(railCountdown(7.9 * 60 * minute)).toMatchObject({ short: '7h', tone: 'soon' });
  expect(railCountdown(9 * 60 * minute)).toMatchObject({ short: '9h', tone: 'later' });
  expect(railCountdown(3 * 24 * 60 * minute)).toMatchObject({ short: '3d', tone: 'later' });
  expect(railCountdown(0)).toMatchObject({ short: 'now', tone: 'now' });
});

it('keeps Alt+1..5 on Today, Backlog, Calendar, Games and Settings even when the dock reorders', () => {
  // Upright: the dock shows Calendar, Games, Today, Backlog, Settings.
  const fallback = window.matchMedia;
  vi.stubGlobal('matchMedia', (query: string) => ({
    ...fallback(query),
    matches: query === '(orientation: portrait)' || fallback(query).matches,
  }));
  try {
    withGames();
    useUI.setState({ lastGameId: null });
    renderRail();
    const nav = within(screen.getByRole('navigation', { name: 'Primary' }));
    const places = nav
      .getAllByRole('button')
      .filter((button) => button.classList.contains('rail-place'))
      .map((button) => button.textContent);
    expect(places).toEqual(['Calendar', 'Games', 'Today', 'Backlog', 'Settings']);
    expect(nav.getByRole('button', { name: 'Backlog' })).toHaveAttribute('aria-keyshortcuts', 'Alt+2');
    expect(nav.getByRole('button', { name: 'Calendar' })).toHaveAttribute('aria-keyshortcuts', 'Alt+3');
    expect(nav.getByRole('button', { name: 'Settings' })).toHaveAttribute('aria-keyshortcuts', 'Alt+5');
    fireEvent.keyDown(document, { key: '2', altKey: true });
    expect(useUI.getState().tab).toBe('backlog');
    fireEvent.keyDown(document, { key: '3', altKey: true });
    expect(useUI.getState().tab).toBe('timeline');
    fireEvent.keyDown(document, { key: '4', altKey: true });
    expect(useUI.getState()).toMatchObject({ tab: 'home', focusedGameId: 'first' });
    fireEvent.keyDown(document, { key: '5', altKey: true });
    expect(useUI.getState().tab).toBe('settings');
    fireEvent.keyDown(document, { key: '1', altKey: true });
    expect(useUI.getState().tab).toBe('today');
  } finally {
    vi.unstubAllGlobals();
  }
});

it('tags two accounts of one game on their coins, and only then', () => {
  const state = emptyState();
  state.games = [
    makeGame({ id: 'main', name: 'Genshin Impact', presetKey: 'genshin', accountLabel: 'Main', sort: 0 }),
    makeGame({ id: 'alt', name: 'Genshin Impact', presetKey: 'genshin', tz: 'Etc/GMT+5', sort: 1 }),
    makeGame({ id: 'solo', name: 'Honkai: Star Rail', presetKey: 'hsr', accountLabel: 'Only', sort: 2 }),
  ];
  useApp.setState({ state });
  renderRail();
  const games = within(screen.getByRole('group', { name: 'Games' }));
  const region = serverRegionLabel('Etc/GMT+5', Date.now());
  const main = games.getByRole('button', { name: 'Genshin Impact, Main' });
  const alt = games.getByRole('button', { name: `Genshin Impact, ${region}` });
  expect(main.querySelector('.rail-game-tag')).toHaveTextContent('Main');
  expect(alt.querySelector('.rail-game-tag')).toHaveTextContent(region);
  // A game tracked once keeps its label in its name but needs no tag.
  const solo = games.getByRole('button', { name: 'Honkai: Star Rail, Only' });
  expect(solo.querySelector('.rail-game-tag')).toBeNull();
});

/** An upright screen: the rail is the dock along the bottom. */
function upright() {
  const fallback = window.matchMedia;
  vi.stubGlobal('matchMedia', (query: string) => ({
    ...fallback(query),
    matches: query === '(orientation: portrait)' || fallback(query).matches,
  }));
}

it('upright, keeps the five places and turns sync trouble into a dot on Settings that leads to the fix', () => {
  upright();
  try {
    useApp.setState({ syncStatus: 'error', syncError: 'PC sync failed' });
    renderRail();
    const nav = within(screen.getByRole('navigation', { name: 'Primary' }));
    expect(nav.queryByRole('button', { name: 'Refresh data' })).toBeNull();
    expect(nav.queryByRole('button', { name: /^Sync needs attention/ })).toBeNull();
    const settings = nav.getByRole('button', { name: 'Settings' });
    expect(settings.querySelector('.rail-dot-danger')).not.toBeNull();
    expect(settings).toHaveAccessibleDescription(/Sync needs attention: PC sync failed/);
    expect(screen.getByRole('status')).toHaveTextContent('Sync needs attention: PC sync failed');
    fireEvent.click(settings);
    expect(useUI.getState()).toMatchObject({ tab: 'settings', settingsSection: 'sync' });
  } finally {
    vi.unstubAllGlobals();
  }
});

it("upright, wears the open game's coin on Games, and the shelf only rises when asked and falls on a tap away", () => {
  upright();
  try {
    withGames();
    useUI.setState({ tab: 'home', focusedGameId: 'first', shelfOpen: false });
    renderRail();
    const games = within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Games' });
    expect(games.querySelector('[data-game-logo]')).not.toBeNull();
    expect(games).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(games);
    expect(useUI.getState().shelfOpen).toBe(true);
    // A tap on the page lowers it again.
    fireEvent.pointerDown(document.body);
    expect(useUI.getState().shelfOpen).toBe(false);
  } finally {
    vi.unstubAllGlobals();
  }
});

it('marks Backlog current on the old Notes place too', () => {
  useUI.setState({ tab: 'notes' });
  renderRail();
  const nav = within(screen.getByRole('navigation', { name: 'Primary' }));
  expect(nav.getByRole('button', { name: 'Backlog' })).toHaveAttribute('aria-current', 'page');
});

describe('Today goes to Today at once', () => {
  let stopHistory: () => void = () => undefined;
  beforeEach(() => {
    // A page outside the app lies below its base entry, so a Back past Today is visible.
    history.replaceState({ outside: true }, '');
    history.pushState(null, '');
    stopHistory = initWorkspaceHistory();
    vi.mocked(window.scrollTo).mockClear();
  });
  afterEach(() => {
    stopHistory();
    vi.restoreAllMocks();
    document.querySelectorAll('.focus-workspace').forEach((node) => node.remove());
  });

  /** Today's list, then game A, then game B opened over it: the history a rail click must not step back through. */
  function openTwoGames() {
    withGames();
    recordWorkspaceHistory('first');
    recordWorkspaceHistory('second');
    useUI.setState({ tab: 'home', focusedGameId: 'second' });
    const page = document.createElement('div');
    page.className = 'focus-workspace';
    document.body.append(page);
  }

  /** Settles once history reaches the app's base entry, which names no game. */
  const atBase = () =>
    waitFor(() =>
      expect(history.state).toMatchObject({ memoriaWorkspace: null, memoriaDepth: 0, memoriaTab: 'today' }),
    );
  /** Browser Back, resolved once its popstate has been handled. */
  const pressBack = () =>
    new Promise<void>((resolve) => {
      window.addEventListener('popstate', () => setTimeout(resolve, 0), { once: true });
      history.back();
    });

  it('lands on Today from a game opened over another, without a Back step onto the first game', async () => {
    openTwoGames();
    const back = vi.spyOn(history, 'back');
    renderRail();
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' }));
    // Synchronous: the route changes in the click; history unwinds behind it.
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
    expect(back).not.toHaveBeenCalled();
    await atBase();
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
  });

  it('T → A → Today → Back leaves the app instead of reopening A', async () => {
    withGames();
    recordWorkspaceHistory('first');
    useUI.setState({ tab: 'home', focusedGameId: 'first' });
    renderRail();
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' }));
    await atBase();
    await pressBack();
    expect(history.state).toEqual({ outside: true });
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
  });

  it('T → A → B → Today → Back lands on neither game', async () => {
    openTwoGames();
    renderRail();
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' }));
    await atBase();
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
    await pressBack();
    expect(history.state).toEqual({ outside: true });
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
  });

  it('closes the drawer and the shelf, and on Today returns to its top', () => {
    withGames();
    useUI.setState({ tab: 'today', focusedGameId: null, drawerOpen: true, drawerGameId: 'first', shelfOpen: true });
    renderRail();
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' }));
    expect(useUI.getState()).toMatchObject({ tab: 'today', drawerOpen: false, shelfOpen: false });
    expect(window.scrollTo).toHaveBeenCalledWith({ top: 0, behavior: 'instant' });
  });

  it('goes from another place to Today without touching its saved scroll', () => {
    useUI.setState({ tab: 'timeline', focusedGameId: 'first' });
    renderRail();
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Primary' })).getByRole('button', { name: 'Today' }));
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
    expect(window.scrollTo).not.toHaveBeenCalled();
  });

  it('goes to Today with Alt+1 from a game opened over another', () => {
    openTwoGames();
    const back = vi.spyOn(history, 'back');
    renderRail();
    fireEvent.keyDown(document, { key: '1', altKey: true });
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
    expect(back).not.toHaveBeenCalled();
  });

  it('leaves a game opened over another for Today, not for the first game', async () => {
    openTwoGames();
    const back = vi.spyOn(history, 'back');
    closeWorkspace();
    expect(back).not.toHaveBeenCalled();
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
    await atBase();
    await pressBack();
    expect(history.state).toEqual({ outside: true });
    expect(useUI.getState()).toMatchObject({ tab: 'today', focusedGameId: null });
  });

  it('still lets Back own leaving a single game opened from Today', () => {
    withGames();
    recordWorkspaceHistory('first');
    useUI.setState({ tab: 'home', focusedGameId: 'first' });
    const page = document.createElement('div');
    page.className = 'focus-workspace';
    document.body.append(page);
    const back = vi.spyOn(history, 'back').mockImplementation(() => undefined);
    closeWorkspace();
    expect(back).toHaveBeenCalledOnce();
  });
});
