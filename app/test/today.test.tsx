import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { ReactElement } from 'react';
import { completionId, emptyState, taskPeriodKey, type AppState, type Game } from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { TodayPage } from '../src/components/Today';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';
import { TooltipProvider } from '../src/components/ui';
import { gameAccountTag } from '../src/components/roster';
import { makeTask } from '../../shared/test/helpers';

// Story lines from a fixture catalog: a two-act chain, a lone main quest, and an unchained pool.
const CATALOG = vi.hoisted(() => {
  const quest = (id: string, title: string, parts: number, kind: 'main' | 'story', requires: string[] = []) => ({
    id,
    kind,
    series: kind === 'main' ? 'Chapter VII' : 'Agent Trust',
    title,
    characters: [],
    requires,
    parts: Array.from({ length: parts }, (_, i) => ({ id: String(i + 1), title: `${title} ${i + 1}`, characters: [] })),
  });
  return [
    quest('archon-ch7-act4', 'Act IV', 2, 'main'),
    quest('archon-ch7-act5', 'Act V', 3, 'main', ['archon-ch7-act4']),
    quest('lone-mission', 'Lone mission', 1, 'main'),
    ...Array.from({ length: 5 }, (_, i) => quest(`trust-${i}`, `Trust ${i}`, 1, 'story')),
  ];
});
vi.mock('../src/data/quest-catalogs', () => {
  const loaded = { key: 'genshin', quests: CATALOG, lines: [], reviewed: null, skipped: 0, error: '' };
  return {
    useQuestCatalogs: (keys: (string | null)[]) => (keys.includes('genshin') ? { genshin: loaded } : {}),
    useQuestCatalog: (key: string | null) => (key === 'genshin' ? loaded : null),
    loadQuestCatalog: async () => loaded,
  };
});

const NOW = Date.UTC(2026, 9, 6, 12);
const game = (id: string, sort: number): Game => ({
  id,
  name: id,
  short: id.slice(0, 2),
  color: '#88bbff',
  icon: '',
  platform: 'both',
  tz: 'UTC',
  dailyResetHour: 4,
  weeklyResetDay: 1,
  monthlyResetDay: 1,
  paused: false,
  sort,
  updatedAt: NOW,
});

function fixture(): AppState {
  const state = emptyState();
  state.games = [
    game('Near cap', 0),
    game('Can rest', 1),
    { ...game('Paused game', 2), paused: true },
    game('Unknown reading', 3),
  ];
  state.resources = state.games.map((item) => ({
    id: `resource-${item.id}`,
    gameId: item.id,
    name: 'Energy',
    cap: 200,
    regenMinutes: 8,
    kind: 'regen',
    sort: 0,
    updatedAt: NOW,
  }));
  state.snapshots = [
    {
      id: 'near',
      resourceId: 'resource-Near cap',
      value: 195,
      takenAt: NOW - 120_000,
      provenance: { kind: 'account', observedAt: NOW - 120_000, importedAt: NOW, provider: 'hoyolab' },
    },
    { id: 'rest', resourceId: 'resource-Can rest', value: 10, takenAt: NOW },
    { id: 'paused', resourceId: 'resource-Paused game', value: 200, takenAt: NOW },
  ];
  return state;
}

// Rows and the embedded card carry tooltips, which the real app supplies at the root.
const show = (ui: ReactElement) => render(<TooltipProvider>{ui}</TooltipProvider>);
const row = (name: string) => screen.getByRole('button', { name: `Open ${name}`, exact: true });

beforeEach(() => {
  useApp.setState({ state: fixture(), loaded: true });
  useUI.setState({
    tab: 'today',
    sheet: null,
    focusedGameId: null,
    todayView: 'games',
    scopedGameId: null,
    backlogFocusRef: null,
    drawerOpen: false,
    undoNotice: null,
  });
});

it('lists every game in one list, soonest first, with paused games last', () => {
  show(<TodayPage now={NOW} />);
  const list = screen.getByRole('list', { name: 'Games' });
  const names = within(list)
    .getAllByRole('button')
    .map((button) => button.getAttribute('data-roster-game'));
  expect(names[0]).toBe('Near cap');
  expect(names.at(-1)).toBe('Paused game');
  expect(names).toHaveLength(4);
  expect(row('Unknown reading')).toHaveAccessibleDescription(/No Energy reading yet/);
});

it('shows only games, with no group headings or cross-game panel', () => {
  show(<TodayPage now={NOW} />);
  expect(screen.queryByRole('region', { name: 'Needs attention' })).not.toBeInTheDocument();
  expect(screen.queryByRole('region', { name: 'Across every game' })).not.toBeInTheDocument();
  expect(screen.queryByText('Your games')).not.toBeInTheDocument();
});

it('says when the value was entered and labels current projections as estimates', () => {
  show(<TodayPage now={NOW} />);
  expect(row('Near cap')).toHaveAccessibleDescription(/Estimated 195 of 200 Energy, entered 2m ago/);
  expect(within(row('Near cap')).getByText('195')).toBeInTheDocument();
  expect(screen.queryByText(/live/i)).not.toBeInTheDocument();
});

it('treats a starting guess as no reading, and clamps age when the device clock moves back', () => {
  const state = fixture();
  state.snapshots[0]!.provenance = {
    kind: 'estimate',
    observedAt: NOW + 60_000,
    importedAt: NOW,
  };
  useApp.setState({ state });
  show(<TodayPage now={NOW} />);
  // A guess must not project a confident cap time (F2).
  expect(row('Near cap')).toHaveAccessibleDescription(/No Energy reading yet/);
  state.snapshots[0]!.provenance = { kind: 'manual', observedAt: NOW + 60_000, importedAt: NOW };
  act(() => useApp.setState({ state: { ...state, snapshots: [...state.snapshots] } }));
  expect(row('Near cap')).toHaveAccessibleDescription(/Estimated 195 of 200 Energy, entered just now/);
});

it('opens a paused game on its own page too, where tracking resumes', () => {
  show(<TodayPage now={NOW} />);
  fireEvent.click(screen.getByRole('button', { name: 'Open Paused game', description: /^Paused\. / }));
  expect(useUI.getState()).toMatchObject({ tab: 'home', focusedGameId: 'Paused game' });
});

it('offers a first game and PC connection for an empty roster', () => {
  useApp.setState({ state: emptyState() });
  show(<TodayPage now={NOW} />);
  fireEvent.click(screen.getByRole('button', { name: 'Add a game' }));
  expect(useUI.getState().sheet).toEqual({ kind: 'addGame' });
  fireEvent.click(screen.getByRole('button', { name: 'Connect to PC' }));
  expect(useUI.getState().tab).toBe('settings');
});

it('opens a game straight on its own page at every width, with no card beside the list', () => {
  show(<TodayPage now={NOW} />);
  // A wide window (the test's) has no side card and no extra step.
  expect(screen.queryByRole('region', { name: /card$/ })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Open full page' })).toBeNull();
  expect(row('Can rest')).not.toHaveAttribute('aria-pressed');
  fireEvent.click(row('Can rest'));
  expect(useUI.getState().tab).toBe('home');
  expect(useApp.getState().state.games.find((game) => game.id === useUI.getState().focusedGameId)?.name).toBe(
    'Can rest',
  );
});

it('opens on Steps: one list ordered by deadline, and the switch keeps the ranked games', () => {
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  const view = screen.getByRole('radiogroup', { name: 'Today view' });
  expect(within(view).getByRole('radio', { name: 'Steps' })).toHaveAttribute('aria-checked', 'true');
  // 195 of 200 at 8 minutes a point caps within the hour; 10 of 200 caps after a day.
  const hour = screen.getByRole('region', { name: 'Within the hour' });
  expect(within(hour).getAllByRole('button', { name: /^Energy / })).toHaveLength(1);
  // Every other bar is still here to enter, under its own heading, and never counted as a step.
  const other = screen.getByRole('region', { name: 'Other bars' });
  expect(within(other).getAllByRole('button', { name: /^Energy / })).toHaveLength(2);
  expect(within(other).getByText('Enter reading')).toBeInTheDocument();
  // The rest of the week sits in the side column, with what is coming.
  const week = screen.getByRole('region', { name: 'This week' });
  expect(week).toHaveTextContent('Energy caps');
  expect(screen.getByRole('complementary', { name: 'Coming up' })).toContainElement(week);
  // Paused games have no steps.
  expect(screen.queryByText(/Paused game/)).not.toBeInTheDocument();
  fireEvent.click(within(view).getByRole('radio', { name: 'Games' }));
  expect(useUI.getState().todayView).toBe('games');
  expect(screen.getByRole('list', { name: 'Games' })).toBeInTheDocument();
});

it('keeps a step in place while its value is typed, and commits through the store', () => {
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  const input = within(screen.getByRole('region', { name: 'Within the hour' })).getByLabelText('Energy current value');
  fireEvent.focus(input);
  fireEvent.change(input, { target: { value: '20' } });
  // Still the same row while typing, even though 20 no longer caps within the day.
  expect(screen.getByRole('region', { name: 'Within the hour' })).toContainElement(input);
  fireEvent.keyDown(input, { key: 'Enter' });
  const snap = useApp
    .getState()
    .state.snapshots.find((item) => item.resourceId === 'resource-Near cap' && item.value === 20);
  expect(snap).toBeDefined();
});

it('moves Enter from one reading to the next in Steps, and Shift+Enter back', () => {
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  const inputs = screen.getAllByLabelText('Energy current value');
  expect(inputs.length).toBeGreaterThan(1);
  const [first, second] = inputs as [HTMLElement, HTMLElement];
  act(() => second.focus());
  fireEvent.keyDown(second, { key: 'Enter', shiftKey: true });
  expect(first).toHaveFocus();
  fireEvent.keyDown(first, { key: 'Enter' });
  expect(second).toHaveFocus();
});

it('counts only steps as done or open, never the other bars', () => {
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  // Two other bars are listed, one of them never read, with no fake countdown.
  const other = screen.getByRole('region', { name: 'Other bars' });
  expect(within(other).getAllByText('Enter reading')).toHaveLength(1);
  expect(within(other).getByText(/not read yet/)).toBeInTheDocument();
  expect(document.querySelector('.today-progress')).toHaveTextContent('0/1 done');
  // The reading says how far from full; no "N to full" sum repeats it.
  expect(screen.queryByText(/to full/)).not.toBeInTheDocument();
});

it('keeps a phone bar to one row, with one button for the view, games, pace and widgets', () => {
  const width = window.innerWidth;
  window.innerWidth = 375;
  try {
    useUI.setState({ todayView: 'steps', todayPace: 'balanced', todayBudgetMinutes: null, awayUntil: null });
    show(<TodayPage now={NOW} />);
    expect(screen.queryByRole('radiogroup', { name: 'Today view' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /^Games shown:/ })).not.toBeInTheDocument();
    // The button names its view and every filter off its default.
    fireEvent.click(screen.getByRole('button', { name: 'Today options: Steps, Balanced' }));
    const sheet = screen.getByRole('dialog', { name: 'Today options' });
    expect(within(sheet).getByRole('radiogroup', { name: 'Pace' })).toBeInTheDocument();
    expect(within(sheet).getByRole('radiogroup', { name: 'Time budget' })).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: 'Games shown: All games' })).toBeInTheDocument();
    expect(within(sheet).getByRole('button', { name: /^Widgets/ })).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(within(sheet).getByRole('radio', { name: 'Games' }));
    expect(useUI.getState().todayView).toBe('games');
    expect(screen.getByRole('button', { name: 'Today options: Games, Balanced' })).toBeInTheDocument();
  } finally {
    window.innerWidth = width;
    useUI.setState({ todayPace: 'full' });
  }
});

it('says when the order is held, and re-sorts on request', async () => {
  const state = fixture();
  state.tasks = [makeTask({ id: 'commissions', gameId: 'Can rest', name: 'Commissions' })];
  useApp.setState({ state });
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  // The live region is always there, so the pill is announced when it opens; it starts folded away.
  const live = screen.getByRole('status');
  expect(within(live).queryByRole('button', { name: /Re-sort now/ })).not.toBeInTheDocument();
  const tick = screen.getByRole('button', { name: 'Mark Commissions done' });
  fireEvent.focus(tick);
  fireEvent.click(tick);
  // Ticked in place: the row stays where it was until asked.
  expect(live).toHaveTextContent('Order paused · Re-sort now');
  const fold = live.querySelector('.reveal')!;
  await waitFor(() => expect(fold).toHaveAttribute('data-open'));
  fireEvent.click(within(live).getByRole('button', { name: /Re-sort now/ }));
  expect(fold).not.toHaveAttribute('data-open');
  expect(screen.getByRole('region', { name: 'Done today' })).toBeInTheDocument();
});

it('opens a game from its row on Games, and never ticks its dailies', () => {
  const state = fixture();
  state.tasks = [makeTask({ id: 'commissions', gameId: 'Can rest', name: 'Commissions' })];
  useApp.setState({ state });
  show(<TodayPage now={NOW} />);
  expect(screen.queryByRole('button', { name: /^Tick all Can rest dailies/ })).not.toBeInTheDocument();
  fireEvent.click(row('Can rest'));
  expect(useUI.getState()).toMatchObject({ tab: 'home', focusedGameId: 'Can rest' });
  expect(useApp.getState().state.completions).toHaveLength(0);
});

it('tells two accounts of one game apart everywhere', () => {
  const state = fixture();
  state.games = [
    { ...state.games[0]!, presetKey: 'genshin', tz: 'Etc/GMT-1' },
    { ...state.games[1]!, presetKey: 'genshin', tz: 'Etc/GMT+5' },
    { ...state.games[3]!, accountLabel: 'Alt' },
  ];
  expect(gameAccountTag(state.games[0]!, state.games, NOW)).toBe('EU');
  expect(gameAccountTag(state.games[1]!, state.games, NOW)).toBe('NA');
  expect(gameAccountTag(state.games[2]!, state.games, NOW)).toBe('Alt');
  // A game tracked once, with no label of its own, needs no tag.
  expect(gameAccountTag({ ...state.games[2]!, accountLabel: '  ' }, state.games, NOW)).toBe('');
  // A deleted twin no longer counts.
  expect(gameAccountTag(state.games[0]!, [state.games[0]!, { ...state.games[1]!, deleted: true }], NOW)).toBe('');
  useApp.setState({ state });
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);
  const hour = screen.getByRole('region', { name: 'Within the hour' });
  expect(within(hour).getByRole('button', { name: /^Energy .* · EU/ })).toBeInTheDocument();
  expect(within(screen.getByRole('region', { name: 'Other bars' })).getByText('Alt')).toBeInTheDocument();
});

it('offers undo after resetting a done count task or restarting a timer task on Today', () => {
  const state = fixture();
  const targetGame = state.games[1]!;
  const domains = makeTask({
    id: 'domains',
    gameId: targetGame.id,
    name: 'Domains',
    mode: 'count',
    countTarget: 3,
  });
  const expeditions = makeTask({
    id: 'expeditions',
    gameId: targetGame.id,
    name: 'Expeditions',
    mode: 'timer',
    timerDurationMinutes: 1200,
    timerEndsAt: NOW - 60_000,
  });
  const domainsPeriod = taskPeriodKey(targetGame, domains, NOW);
  state.tasks = [domains, expeditions];
  state.completions = [
    {
      id: completionId(domains.id, domainsPeriod),
      taskId: domains.id,
      periodKey: domainsPeriod,
      done: true,
      countDone: 3,
      updatedAt: NOW,
    },
  ];
  useApp.setState({ state, loaded: true });
  useUI.getState().dismissUndo();
  useUI.setState({ todayView: 'steps' });
  show(<TodayPage now={NOW} />);

  fireEvent.click(screen.getByRole('button', { name: /Done today/ }));
  fireEvent.click(screen.getByRole('button', { name: /^Domains: 3 of 3 done/ }));
  const countNotice = useUI.getState().undoNotice;
  expect(countNotice?.text).toBe('Domains reset');
  expect(useApp.getState().state.completions.find((c) => c.taskId === domains.id)?.countDone).toBe(0);
  act(() => countNotice?.undo());
  expect(useApp.getState().state.completions.find((c) => c.taskId === domains.id)?.countDone).toBe(3);

  fireEvent.click(screen.getByRole('button', { name: /^Expeditions:/ }));
  const timerNotice = useUI.getState().undoNotice;
  expect(timerNotice?.text).toBe('Expeditions timer started');
  expect(useApp.getState().state.tasks.find((t) => t.id === expeditions.id)?.timerEndsAt).toBeGreaterThan(NOW);
  act(() => timerNotice?.undo());
  expect(useApp.getState().state.tasks.find((t) => t.id === expeditions.id)?.timerEndsAt).toBe(NOW - 60_000);
});

describe('one game in scope', () => {
  it('narrows the games, steps and agenda to it and shows its strip', () => {
    useUI.setState({ scopedGameId: 'Can rest' });
    show(<TodayPage now={NOW} />);
    expect(screen.getByRole('button', { name: /^Games shown: Can rest/ })).toBeInTheDocument();
    const names = within(screen.getByRole('list', { name: 'Games' }))
      .getAllByRole('button')
      .map((button) => button.getAttribute('data-roster-game'));
    expect(names).toEqual(['Can rest']);
    expect(screen.getByRole('group', { name: 'Can rest at a glance' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Drawer' }));
    expect(useUI.getState()).toMatchObject({ drawerOpen: true, drawerGameId: 'Can rest' });
  });

  it('shows every game again when the scope is All, or the scoped game has gone', () => {
    useUI.setState({ scopedGameId: 'gone' });
    show(<TodayPage now={NOW} />);
    expect(within(screen.getByRole('list', { name: 'Games' })).getAllByRole('button')).toHaveLength(4);
    expect(screen.queryByRole('group', { name: /at a glance/ })).toBeNull();
  });
});

describe('Next in story', () => {
  const DAY = 86_400_000;
  function withGenshin() {
    const state = fixture();
    state.games = [...state.games, { ...game('GI', 4), name: 'Genshin Impact', presetKey: 'genshin' }];
    state.events = [
      {
        id: 'reward',
        gameId: 'GI',
        name: 'Hour of Ruin reward',
        type: 'event',
        sourceKey: 'genshin:21970',
        start: NOW - DAY,
        end: NOW + 3 * DAY,
        dailyTouch: false,
        notify: true,
        notes: '',
        updatedAt: NOW,
      },
    ];
    useApp.setState({ state });
  }
  // The rows still in the list; a ticked one fades out for a beat first.
  const storyRefs = () =>
    [...document.querySelectorAll('[data-story-ref]')]
      .filter((item) => !item.closest('[data-leaving]'))
      .map((item) => item.getAttribute('data-story-ref'));

  it('surfaces one part per requires chain and the part a live event pays for, never a pool', () => {
    withGenshin();
    show(<TodayPage now={NOW} />);
    expect(screen.getByRole('heading', { name: 'Next in story' })).toBeInTheDocument();
    // The chain's next part, and Act V part 1 for the live reward event; no lone mission, no trust quests.
    expect(storyRefs()).toEqual(['archon-ch7-act4|1', 'archon-ch7-act5|1']);
    const linked = document.querySelector('[data-story-ref="archon-ch7-act5|1"]')!;
    expect(linked).toHaveTextContent('3d');
  });

  it('moves along the chain one part at a time as parts are ticked, with an Undo', () => {
    withGenshin();
    show(<TodayPage now={NOW} />);
    fireEvent.click(screen.getByRole('button', { name: 'Mark Act IV 1 done' }));
    expect(useApp.getState().state.questMarks.find((mark) => mark.id === 'GI|archon-ch7-act4|1')?.state).toBe('done');
    expect(storyRefs()).toEqual(['archon-ch7-act4|2', 'archon-ch7-act5|1']);
    // The ticked part leaves on a beat, after its check lands, and cannot be ticked twice meanwhile.
    const leaving = document.querySelector('[data-leaving]')!;
    expect(leaving.querySelector('[data-story-ref]')).toHaveAttribute('data-story-ref', 'archon-ch7-act4|1');
    expect(leaving).toHaveAttribute('inert');
    const notice = useUI.getState().undoNotice!;
    expect(notice.text).toBe('Act IV 1 done');
    // Undo during the beat keeps the row: it never left.
    act(() => notice.undo());
    expect(storyRefs()).toEqual(['archon-ch7-act4|1', 'archon-ch7-act5|1']);
    expect(document.querySelector('[data-leaving]')).toBeNull();
  });

  it('lets a ticked part go once its beat ends', () => {
    vi.useFakeTimers();
    try {
      withGenshin();
      show(<TodayPage now={NOW} />);
      fireEvent.click(screen.getByRole('button', { name: 'Mark Act IV 1 done' }));
      expect(document.querySelector('[data-leaving] [data-story-ref="archon-ch7-act4|1"]')).not.toBeNull();
      act(() => vi.advanceTimersByTime(1000));
      expect(document.querySelector('[data-story-ref="archon-ch7-act4|1"]')).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it('opens a part on its branch in the Backlog', () => {
    withGenshin();
    show(<TodayPage now={NOW} />);
    fireEvent.click(screen.getByRole('button', { name: /^Act IV 1/ }));
    expect(useUI.getState()).toMatchObject({
      tab: 'backlog',
      backlogPreset: 'all',
      scopedGameId: 'GI',
      backlogFocusRef: 'archon-ch7-act4|1',
    });
  });

  it('follows the scope: another game in scope shows no story', () => {
    withGenshin();
    useUI.setState({ scopedGameId: 'Can rest' });
    show(<TodayPage now={NOW} />);
    expect(screen.queryByRole('heading', { name: 'Next in story' })).toBeNull();
  });
});

describe('Today pinboard and companion events', () => {
  it('shows 1–2 simultaneous ending events directly without +1 truncation and lets each be ticked', () => {
    const state = fixture();
    const g = state.games[1]!;
    state.events = [
      {
        id: 'ev-a',
        gameId: g.id,
        name: 'Frames of Fierce Splendor',
        type: 'event',
        start: NOW - 86_400_000,
        end: NOW + 3 * 3_600_000,
        dailyTouch: false,
        notify: true,
        notes: '',
        updatedAt: NOW,
      },
      {
        id: 'ev-b',
        gameId: g.id,
        name: 'Chronicle of Shifting Stars',
        type: 'event',
        start: NOW - 86_400_000,
        end: NOW + 3 * 3_600_000,
        dailyTouch: false,
        notify: true,
        notes: '',
        updatedAt: NOW,
      },
    ];
    useApp.setState({ state, loaded: true });
    useUI.setState({ todayView: 'steps' });
    show(<TodayPage now={NOW} />);

    expect(screen.getByText('Frames of Fierce Splendor')).toBeInTheDocument();
    expect(screen.getByText('Chronicle of Shifting Stars')).toBeInTheDocument();
    expect(screen.queryByText(/ends · \+1/)).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Mark Chronicle of Shifting Stars done' }));
    expect(useApp.getState().state.events.find((ev) => ev.id === 'ev-b')?.done).toBe(true);
  });

  it('lets the user hide, pin, and reset Today pinboard widgets', () => {
    useUI.getState().resetTodayWidgets();
    useUI.setState({ todayView: 'steps' });
    show(<TodayPage now={NOW} />);

    expect(screen.getByText('Daily Pulse')).toBeInTheDocument();
    expect(screen.getByText('Next Checkpoints')).toBeInTheDocument();
    expect(screen.getByText('Drops & Banners')).toBeInTheDocument();
    // Energy Radar repeats the energy steps, so it starts off.
    expect(screen.queryByText('Energy Radar')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Hide Drops & Banners widget' }));
    expect(screen.queryByText('Drops & Banners')).toBeNull();

    act(() => useUI.getState().toggleTodayWidget('upcoming'));
    expect(screen.queryByRole('complementary', { name: 'Coming up' })).toBeNull();

    act(() => useUI.getState().resetTodayWidgets());
    expect(screen.getByText('Drops & Banners')).toBeInTheDocument();
    expect(screen.getByRole('complementary', { name: 'Coming up' })).toBeInTheDocument();
  });
});
