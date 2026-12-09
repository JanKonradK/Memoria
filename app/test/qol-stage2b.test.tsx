import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import {
  emptyState,
  type AppState,
  type CatalogQuest,
  type ChecklistItem,
  type CustomQuest,
  type GameEvent,
} from '@memoria/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame, makeResource, makeSnapshot, makeTask } from '../../shared/test/helpers';
import { BacklogPage } from '../src/components/Backlog';
import { TooltipProvider } from '../src/components/ui';
import { ActiveNowChips } from '../src/components/today/ActiveNow';
import { ModeControl } from '../src/components/today/ModeControl';
import { SweepButton } from '../src/components/today/SweepButton';
import { WrapUpCard } from '../src/components/today/WrapUpCard';
import { GameStrip } from '../src/components/workspace/GameStrip';
import { dismissWrapUp, finishSession, startSession, useSession } from '../src/session-focus';
import { useApp } from '../src/store';
import { DEFAULT_BACKLOG_VIEW, useUI } from '../src/ui-store';

vi.mock('../src/connectors-state', async (original) => ({
  ...(await original<typeof import('../src/connectors-state')>()),
  isHoyolabLinked: () => true,
}));

const CATALOG = vi.hoisted((): CatalogQuest[] => {
  const quest = (id: string, title: string, version: string, requires: string[] = []): CatalogQuest => ({
    id,
    kind: 'main',
    series: 'Chapter VII',
    title,
    version,
    characters: [],
    requires,
    parts: [{ id: '1', title: `${title} part 1`, characters: [] }],
  });
  return [
    quest('archon-ch7-act5', 'Hour of Ruin', '6.2'),
    quest('archon-ch7-act6', 'A Yesterday Sent From Beyond', '6.3', ['archon-ch7-act5']),
  ];
});
vi.mock('../src/data/quest-catalogs', () => {
  const loaded = { key: 'genshin', quests: CATALOG, lines: [], reviewed: '2026-12-01', skipped: 0, error: '' };
  const withGenshin = { genshin: loaded };
  return {
    useQuestCatalogs: (keys: (string | null)[]) => (keys.includes('genshin') ? withGenshin : {}),
    useQuestCatalog: (key: string | null) => (key === 'genshin' ? loaded : null),
    loadQuestCatalog: async () => loaded,
  };
});

const NOW = Date.UTC(2026, 11, 8, 12);
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const genshin = makeGame({ id: 'g', name: 'Genshin Impact', short: 'GI', presetKey: 'genshin', tz: 'UTC' });
const event = (over: Partial<GameEvent>): GameEvent => ({
  id: 'e',
  gameId: 'g',
  name: 'Event',
  type: 'event',
  start: NOW - DAY,
  end: NOW + 7 * DAY,
  dailyTouch: false,
  notify: true,
  notes: '',
  updatedAt: 1,
  ...over,
});

function seed(over: Partial<AppState> = {}): void {
  useApp.setState({
    loaded: true,
    state: { ...emptyState(), games: [genshin], settings: { ...emptyState().settings, localTz: 'UTC' }, ...over },
  });
}

const backlog = () =>
  render(
    <TooltipProvider>
      <BacklogPage now={NOW} scopedGameId="g" />
    </TooltipProvider>,
  );
const item = (ref: string) => document.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`);

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1280 });
  useUI.setState({
    undoNotice: null,
    todayPace: 'full',
    todayBudgetMinutes: null,
    awayUntil: null,
    sheet: null,
    backlogView: DEFAULT_BACKLOG_VIEW,
  });
  useSession.setState({ session: null, pendingWrapUp: null });
  seed();
});

afterEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 });
  vi.useRealTimers();
});

describe('Backlog authoring, locks and aliases', () => {
  it('shows a lock pill that jumps to the prerequisite, with no button inside any tree item', () => {
    backlog();
    fireEvent.click(item('ser:chapter-vii')!.querySelector('.ws-tree-twisty')!);
    const locked = item('archon-ch7-act6')!;
    expect(within(locked).getByText('Needs Hour of Ruin')).toBeInTheDocument();
    expect(document.querySelectorAll('[role="treeitem"] button')).toHaveLength(0);
    fireEvent.click(locked.querySelector('[data-lock]')!);
    const peek = screen.getByRole('complementary', { name: 'Details' });
    expect(within(peek).getByRole('heading', { name: 'Hour of Ruin' })).toBeInTheDocument();
  });

  it('offers a Needs button in the peek that jumps too', () => {
    backlog();
    fireEvent.click(item('ser:chapter-vii')!.querySelector('.ws-tree-twisty')!);
    fireEvent.click(item('archon-ch7-act6')!);
    const peek = screen.getByRole('complementary', { name: 'Details' });
    fireEvent.click(within(peek).getByRole('button', { name: 'Needs Hour of Ruin' }));
    expect(within(peek).getByRole('heading', { name: 'Hour of Ruin' })).toBeInTheDocument();
  });

  it('adds a sub-item under the selected node with Undo', () => {
    backlog();
    fireEvent.click(item('ser:chapter-vii')!.querySelector('.ws-tree-twisty')!);
    fireEvent.click(item('archon-ch7-act5')!);
    const peek = screen.getByRole('complementary', { name: 'Details' });
    fireEvent.click(within(peek).getByRole('button', { name: '+ Sub-item' }));
    fireEvent.change(screen.getByLabelText('Sub-item title'), { target: { value: 'Collect the chests' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    const quests = useApp.getState().state.customQuests;
    expect(quests).toEqual([
      expect.objectContaining({
        title: 'Collect the chests',
        gameId: 'g',
        parentRef: 'archon-ch7-act5',
        parentTitle: 'Hour of Ruin',
      }),
    ]);
    expect(useUI.getState().undoNotice?.text).toBe('Added Collect the chests');
    act(() => useUI.getState().undoNotice!.undo());
    expect(useApp.getState().state.customQuests.filter((quest) => !quest.deleted)).toHaveLength(0);
  });

  it('attaches a note with + Note', () => {
    backlog();
    fireEvent.click(item('ser:chapter-vii')!.querySelector('.ws-tree-twisty')!);
    fireEvent.click(item('archon-ch7-act5')!);
    fireEvent.click(screen.getByRole('button', { name: '+ Note' }));
    fireEvent.change(screen.getByLabelText('Note title'), { target: { value: 'Bring Pyro' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    expect(useApp.getState().state.notes).toEqual([
      expect.objectContaining({ title: 'Bring Pyro', attachRef: 'archon-ch7-act5', gameId: 'g' }),
    ]);
  });

  it('adds to Story from the lane header', () => {
    backlog();
    fireEvent.click(screen.getByRole('button', { name: '+ Add' }));
    fireEvent.change(screen.getByLabelText('Quest or task title'), { target: { value: 'Farm Nahida' } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    const [quest] = useApp.getState().state.customQuests;
    expect(quest).toMatchObject({ title: 'Farm Nahida', gameId: 'g' });
    expect(quest!.parentRef).toBeUndefined();
  });

  it('moves a loose end to Story, keeping where it came from out of the row', () => {
    const loose: CustomQuest = {
      id: 'c1',
      gameId: 'g',
      title: 'Orphan task',
      kind: 'side',
      parentRef: 'ev:gone',
      parentTitle: 'Old event',
      updatedAt: 1,
    };
    seed({ customQuests: [loose] });
    backlog();
    fireEvent.click(screen.getByRole('button', { name: /Loose ends/ }));
    expect(within(item('my:c1')!).getByText('Formerly under Old event')).toBeInTheDocument();
    fireEvent.click(item('my:c1')!);
    const peek = screen.getByRole('complementary', { name: 'Details' });
    expect(within(peek).getByText('Formerly under Old event')).toBeInTheDocument();
    fireEvent.click(within(peek).getByRole('button', { name: 'Move to Story' }));
    const moved = useApp.getState().state.customQuests[0]!;
    expect(moved.parentRef).toBeUndefined();
    expect(moved.parentTitle).toBeUndefined();
    expect(useUI.getState().undoNotice?.text).toBe('Moved to Story');
  });

  it('filters to New this patch', () => {
    seed({
      events: [event({ id: 'live', name: 'Live now' }), event({ id: 'soon', name: 'Starts later', start: NOW + DAY })],
    });
    backlog();
    fireEvent.click(screen.getByRole('button', { name: 'New this patch' }));
    expect(screen.getByRole('button', { name: 'New this patch' })).toHaveAttribute('aria-pressed', 'true');
    expect(item('ev:id:live')).not.toBeNull();
    expect(item('ev:id:soon')).toBeNull();
    // The latest version's quest shows; the older one does not.
    expect(item('archon-ch7-act6')).not.toBeNull();
    expect(item('archon-ch7-act5')).toBeNull();
  });

  it('says another device ticked a row a moment ago', () => {
    seed({
      questMarks: [
        {
          id: 'g|archon-ch7-act5',
          gameId: 'g',
          questId: 'archon-ch7-act5',
          state: 'done',
          updatedAt: NOW - 2 * MIN,
          hlc: { wall: NOW - 2 * MIN, counter: 0, device: 'phone-1' },
        },
      ],
    });
    backlog();
    fireEvent.click(item('ser:chapter-vii')!.querySelector('.ws-tree-twisty')!);
    expect(within(item('archon-ch7-act5')!).getByText(/from another device 2m/)).toBeInTheDocument();
  });
});

describe('GameStrip verdict', () => {
  const withResin = (value: number, events: GameEvent[] = []) =>
    seed({
      resources: [makeResource({ id: 'r', gameId: 'g', name: 'Resin' })],
      snapshots: [makeSnapshot({ id: 's', resourceId: 'r', value, takenAt: NOW })],
      events,
    });

  it('works out Safe until on its own', () => {
    withResin(190);
    render(
      <TooltipProvider>
        <GameStrip gameId="g" now={NOW} onOpenDrawer={vi.fn()} />
      </TooltipProvider>,
    );
    expect(screen.getByText('Safe until 13:20')).toBeInTheDocument();
  });

  it('offers the spend that saves the bar from maintenance, with Undo', () => {
    withResin(190, [event({ id: 'm', type: 'maintenance', name: 'Maintenance', start: NOW + 1, end: NOW + 5 * HOUR })]);
    render(
      <TooltipProvider>
        <GameStrip gameId="g" now={NOW} onOpenDrawer={vi.fn()} />
      </TooltipProvider>,
    );
    expect(screen.getByText('Spend 28 before maintenance')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Spend 28 Resin before maintenance' }));
    expect(useUI.getState().undoNotice?.text).toBe('Spent 28 Resin');
  });
});

describe('Today QoL', () => {
  it('shows passive bonuses as chips, never as checkboxes', () => {
    const ley = event({
      id: 'ley',
      name: 'Ley Line Overflow — double Ley Line rewards',
      sourceKey: 'seed:genshin:7.2-ley-line-overflow',
    });
    render(<ActiveNowChips events={[ley]} now={NOW} />);
    const list = screen.getByRole('list', { name: 'Active now' });
    expect(within(list).getByText('2× drops')).toBeInTheDocument();
    expect(within(list).queryByRole('checkbox')).toBeNull();
  });

  it('starts on Full with no budget, and switches pace from the mode control', () => {
    render(<ModeControl state={useApp.getState().state} now={NOW} games={[genshin]} />);
    const trigger = screen.getByRole('button', { name: /Full/ });
    expect(trigger).toHaveTextContent('Full');
    expect(trigger).not.toHaveTextContent(/Away/);
    expect(useUI.getState().todayBudgetMinutes).toBeNull();
    fireEvent.click(trigger);
    fireEvent.click(screen.getByRole('radio', { name: 'Balanced' }));
    expect(useUI.getState().todayPace).toBe('balanced');
    fireEvent.click(screen.getByRole('radio', { name: '15m' }));
    expect(useUI.getState().todayBudgetMinutes).toBe(15);
  });

  it('keeps junk out of the stored mode', () => {
    const merge = useUI.persist.getOptions().merge!;
    const merged = merge(
      { todayPace: 'turbo', todayBudgetMinutes: 7, awayUntil: 'soon', todayFocusGameId: 3 },
      useUI.getState(),
    ) as ReturnType<typeof useUI.getState>;
    expect(merged).toMatchObject({
      todayPace: 'full',
      todayBudgetMinutes: null,
      awayUntil: null,
      todayFocusGameId: null,
    });
  });
});

describe('One-tap sweep', () => {
  // Preset check-in tasks are named for the preset: `genshin-hoyolab`, `hsr-hoyolab`.
  const checkIn = (gameId: string): ChecklistItem => ({
    taskId: `${gameId === 'g' ? 'genshin' : 'hsr'}-hoyolab`,
    gameId,
    name: 'HoYoLAB check-in',
    cadence: 'daily',
    periodKey: '2026-12-08',
    resetAt: NOW + HOUR,
    done: false,
    mode: 'check',
    countDone: 0,
    countTarget: 1,
    timerEndsAt: null,
    timerRunning: false,
    timerReady: false,
    timerDurationMinutes: 0,
    sort: 0,
    core: false,
  });
  beforeEach(() =>
    seed({
      games: [genshin, makeGame({ id: 'h', name: 'Star Rail', short: 'HSR', presetKey: 'hsr' })],
      tasks: [makeTask({ id: 'genshin-hoyolab', gameId: 'g' }), makeTask({ id: 'hsr-hoyolab', gameId: 'h' })],
    }),
  );

  it('claims in turn, spaced out, and ticks each daily under one Undo', async () => {
    const claim = vi.fn(async () => ({ ok: true, status: 'claimed' as const, retcode: 0, message: '' }));
    const delay = vi.fn(async () => undefined);
    render(<SweepButton items={[checkIn('g'), checkIn('h')]} claim={claim} delay={delay} />);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Claim all (2)' })));
    await waitFor(() => expect(useUI.getState().undoNotice?.text).toBe('Claimed 2 check-ins'));
    expect(claim.mock.calls.map(([id]) => id)).toEqual(['g', 'h']);
    expect(delay).toHaveBeenCalledTimes(1);
    expect(delay).toHaveBeenCalledWith(5000);
    expect(useApp.getState().state.completions.filter((row) => row.done)).toHaveLength(2);
  });

  it('stops cleanly on a captcha', async () => {
    const claim = vi.fn(async () => ({ ok: false, status: 'captcha' as const, retcode: 1, message: '' }));
    render(<SweepButton items={[checkIn('g'), checkIn('h')]} claim={claim} delay={async () => undefined} />);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Claim all (2)' })));
    expect(claim).toHaveBeenCalledTimes(1);
    expect(await screen.findByRole('status')).toHaveTextContent('HoYoLAB asked for a check');
  });

  it('turns into Reconnect when the sign-in lapsed', async () => {
    const claim = vi.fn(async () => ({ ok: false, status: 'auth' as const, retcode: -100, message: '' }));
    render(<SweepButton items={[checkIn('g')]} claim={claim} delay={async () => undefined} />);
    await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Claim all (1)' })));
    fireEvent.click(await screen.findByRole('button', { name: 'Reconnect' }));
    expect(useUI.getState().settingsSection).toBe('connections');
  });
});

describe('Wrap-up', () => {
  beforeEach(() =>
    seed({
      resources: [makeResource({ id: 'r', gameId: 'g', name: 'Resin' })],
      snapshots: [makeSnapshot({ id: 's', resourceId: 'r', value: 100, takenAt: NOW - HOUR })],
      tasks: [makeTask({ id: 't', gameId: 'g', name: 'Commissions' })],
    }),
  );

  it('leaves nothing after a short session', () => {
    startSession('g', NOW - 2 * MIN);
    expect(finishSession('g', NOW)).toBeNull();
    expect(useSession.getState().pendingWrapUp).toBeNull();
  });

  it('shows the card after three minutes or more, and Looks right dismisses it', () => {
    startSession('g', NOW - 40 * MIN);
    finishSession('g', NOW);
    render(<WrapUpCard now={NOW} />);
    const card = screen.getByRole('region', { name: 'Genshin Impact wrap-up' });
    expect(card).toHaveTextContent('Played 40m');
    expect(card).toHaveTextContent('1 daily left');
    fireEvent.click(within(card).getByRole('button', { name: '✓ Commissions' }));
    expect(useUI.getState().undoNotice?.text).toBe('Commissions done');
    fireEvent.click(within(card).getByRole('button', { name: 'Looks right ✓' }));
    expect(useSession.getState().pendingWrapUp).toBeNull();
    dismissWrapUp();
  });
});
