import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { emptyState, type AppState, type CatalogQuest, type GameEvent, type QuestMark } from '@memoria/shared';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame } from '../../shared/test/helpers';
import { BacklogPage } from '../src/components/Backlog';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { DEFAULT_BACKLOG_VIEW, useUI } from '../src/ui-store';

// The drawer's parts belong to the game page; here they only show which one is open.
vi.mock('../src/components/workspace/DrawerResources', () => ({
  DrawerResources: ({ game }: { game: { name: string } }) => <p>Resources of {game.name}</p>,
}));
vi.mock('../src/components/game-tabs/GamePulls', () => ({ GamePulls: () => <p>Pulls panel</p> }));
vi.mock('../src/components/GameCodes', () => ({ GameCodes: () => <p>Codes panel</p> }));
vi.mock('../src/components/game-tabs/GameNews', () => ({ GameNews: () => <p>News panel</p> }));

const confirm = vi.hoisted(() => vi.fn(async () => true));
vi.mock('../src/components/ConfirmDialog', async (original) => ({
  ...(await original<typeof import('../src/components/ConfirmDialog')>()),
  confirmDialog: confirm,
}));

// A small catalog in the real shape: a requires chain, and a 60-quest pool.
const CATALOG = vi.hoisted((): CatalogQuest[] => {
  const quest = (id: string, series: string, parts: number, requires: string[] = []): CatalogQuest => ({
    id,
    kind: series === 'Agent Trust' ? 'story' : 'main',
    series,
    title: id === 'archon-ch7-act5' ? 'Hour of Ruin' : id === 'archon-ch7-act6' ? 'A Yesterday Sent From Beyond' : id,
    characters: [],
    requires,
    parts: Array.from({ length: parts }, (_, i) => ({
      id: String(i + 1),
      title: `${id} part ${i + 1}`,
      characters: [],
    })),
  });
  return [
    quest('archon-ch7-act5', 'Chapter VII', 3),
    quest('archon-ch7-act6', 'Chapter VII', 3, ['archon-ch7-act5']),
    ...Array.from({ length: 60 }, (_, i) => quest(`trust-${i}`, 'Agent Trust', 1)),
  ];
});
vi.mock('../src/data/quest-catalogs', () => {
  const loaded = { key: 'genshin', quests: CATALOG, lines: [], reviewed: '2026-12-01', skipped: 0, error: '' };
  const withGenshin = { genshin: loaded };
  const none = {};
  return {
    useQuestCatalogs: (keys: (string | null)[]) => (keys.includes('genshin') ? withGenshin : none),
    useQuestCatalog: (key: string | null) => (key === 'genshin' ? loaded : null),
    loadQuestCatalog: async () => loaded,
  };
});

const NOW = Date.UTC(2026, 11, 8, 12);
const DAY = 86_400_000;
const genshin = makeGame({ id: 'g', name: 'Genshin Impact', short: 'GI', presetKey: 'genshin', sort: 0 });
const hsr = makeGame({ id: 'h', name: 'Star Rail', short: 'HSR', presetKey: 'hsr', sort: 1 });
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
const mark = (ref: string, state: QuestMark['state'] = 'done'): QuestMark => {
  const [questId, partId] = ref.split('|');
  return {
    id: partId != null ? `g|${questId}|${partId}` : `g|${questId}`,
    gameId: 'g',
    questId: questId!,
    ...(partId != null ? { partId } : {}),
    state,
    updatedAt: 1,
  };
};

function seed(over: Partial<AppState> = {}): void {
  useApp.setState({
    loaded: true,
    state: {
      ...emptyState(),
      games: [genshin, hsr],
      events: [
        event({ id: 'flag', name: 'The Grand Defense', sourceKey: 'genshin:21969', end: NOW + 3 * DAY }),
        event({ id: 'hour', name: 'Hour of Ruin reward', sourceKey: 'genshin:21970', end: NOW + 20 * DAY }),
        event({ id: 'ley', name: 'Ley Line Overflow', sourceKey: 'seed:genshin:7.2-ley-line-overflow' }),
        event({ id: 'abyss', name: 'Spiral Abyss', type: 'cycle', end: NOW + 10 * DAY }),
        event({ id: 'banner', name: 'Banner', type: 'banner' }),
        event({ id: 'finished', name: 'Finished event', done: true, end: NOW + 2 * DAY }),
      ],
      notes: [
        { id: 'n1', gameId: 'g', title: 'Loose thought', body: '', sort: 0, updatedAt: 1 },
        {
          id: 'n2',
          gameId: 'g',
          title: 'On Hour of Ruin',
          body: '',
          sort: 1,
          attachRef: 'archon-ch7-act5',
          updatedAt: 1,
        },
      ],
      ...over,
    },
  });
}

function page(props: Parameters<typeof BacklogPage>[0] = {}) {
  return render(
    <TooltipProvider>
      <BacklogPage now={NOW} {...props} />
    </TooltipProvider>,
  );
}

const item = (ref: string) => document.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`)!;
const twisty = (ref: string) => fireEvent.click(item(ref).querySelector('.ws-tree-twisty')!);
const tickRow = async (ref: string) => {
  await act(async () => {
    fireEvent.click(item(ref).querySelector('.ws-tree-tick')!);
  });
};

beforeEach(() => {
  confirm.mockReset();
  confirm.mockResolvedValue(true);
  useUI.setState({ undoNotice: null, backlogView: DEFAULT_BACKLOG_VIEW });
  seed();
});

afterEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 });
});

describe('BacklogPage tree', () => {
  it('shows each game’s lanes, with passive bonuses in Active now and no checkbox on them', () => {
    page({ scopedGameId: 'g' });
    for (const lane of ['Story', 'This patch', 'Endgame'])
      expect(screen.getByRole('heading', { name: new RegExp(`^${lane}`) })).toBeInTheDocument();
    const active = screen.getByRole('list', { name: 'Active now' });
    expect(within(active).getByText('Ley Line Overflow')).toBeInTheDocument();
    expect(active.querySelector('[aria-checked], [role="checkbox"], .ws-tree-tick')).toBeNull();
    expect(item('ev:genshin:21969')).toHaveAttribute('data-kind', 'event');
    expect(item('ev:id:abyss')).toBeInTheDocument();
    expect(document.querySelector('[data-ref="ev:seed:genshin:7.2-ley-line-overflow"]')).toBeNull();
    expect(document.querySelector('[data-ref="ev:id:banner"]')).toBeNull();
    expect(screen.queryByRole('heading', { name: /^Miliastra/ })).toBeNull();
  });

  it('shows a reward event as done through its quest, and filters lanes', () => {
    seed({ questMarks: [mark('archon-ch7-act5|1')] });
    page({ scopedGameId: 'g' });
    expect(item('ev:genshin:21970')).toHaveAttribute('data-derived', 'quest');
    expect(item('ev:genshin:21970')).toHaveAttribute('data-status', 'done');
    fireEvent.click(screen.getByRole('radio', { name: 'Endgame' }));
    expect(screen.queryByRole('heading', { name: /^Story/ })).toBeNull();
    expect(item('ev:id:abyss')).toBeInTheDocument();
  });

  it('ticks a parent with one covering mark and fans out a child untick with an Undo', async () => {
    page({ scopedGameId: 'g' });
    twisty('ser:chapter-vii');
    await tickRow('archon-ch7-act6');
    const marks = () => useApp.getState().state.questMarks.filter((row) => !row.deleted);
    expect(marks().map((row) => row.id)).toEqual(['g|archon-ch7-act6']);
    twisty('archon-ch7-act6');
    await tickRow('archon-ch7-act6|2');
    expect(confirm).not.toHaveBeenCalled();
    expect(
      marks()
        .map((row) => row.id)
        .sort(),
    ).toEqual(['g|archon-ch7-act6|1', 'g|archon-ch7-act6|3']);
    const notice = useUI.getState().undoNotice!;
    expect(notice.text).toBe('A Yesterday Sent From Beyond reopened · 2 kept done');
    act(() => notice.undo());
    expect(marks().map((row) => row.id)).toEqual(['g|archon-ch7-act6']);
  });

  it('asks before fanning out past 50 siblings, and changes nothing on cancel', async () => {
    seed({ questMarks: [mark('ser:agent-trust')] });
    page({ scopedGameId: 'g' });
    twisty('ser:agent-trust');
    confirm.mockResolvedValueOnce(false);
    await tickRow('trust-0');
    expect(confirm).toHaveBeenCalledWith(expect.objectContaining({ title: 'Reopen trust-0?' }));
    expect(useApp.getState().state.questMarks.filter((row) => !row.deleted)).toHaveLength(1);
    await tickRow('trust-0');
    await waitFor(() => expect(useApp.getState().state.questMarks.filter((row) => !row.deleted)).toHaveLength(59));
    expect(useUI.getState().undoNotice?.text).toBe('Agent Trust reopened · 59 kept done');
  });

  it('searches and zooms with a breadcrumb back out', () => {
    page({ scopedGameId: 'g' });
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search the backlog' }), {
      target: { value: 'act6 part 2' },
    });
    expect(item('archon-ch7-act6|2')).toBeInTheDocument();
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search the backlog' }), { target: { value: '' } });
    fireEvent.click(document.querySelector('[data-zoom="ser:chapter-vii"]')!);
    const crumbs = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(within(crumbs).getByText('Chapter VII')).toHaveAttribute('aria-current', 'location');
    expect(item('archon-ch7-act5')).toHaveAttribute('aria-level', '1');
    fireEvent.click(within(crumbs).getByRole('button', { name: 'GI' }));
    expect(screen.queryByRole('navigation', { name: 'Breadcrumb' })).toBeNull();
    // Keyboard/AT users can also zoom from the selected branch details.
    fireEvent.click(item('ser:chapter-vii'));
    const details = screen.getByRole('complementary', { name: 'Details' });
    fireEvent.click(within(details).getByRole('button', { name: 'Zoom in' }));
    expect(screen.getByRole('navigation', { name: 'Breadcrumb' })).toHaveTextContent('Chapter VII');
    fireEvent.click(within(screen.getByRole('navigation', { name: 'Breadcrumb' })).getByRole('button', { name: 'GI' }));
  });

  it('groups every game in scope under its name, and puts unresolvable custom quests in Loose ends', () => {
    seed({
      customQuests: [
        { id: 'c1', gameId: 'g', title: 'Orphan task', kind: 'side', parentRef: 'ev:genshin:gone', updatedAt: 1 },
      ],
    });
    page();
    expect(screen.getByRole('heading', { name: 'Genshin Impact' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Star Rail' })).toBeInTheDocument();
    const loose = screen.getByRole('button', { name: /Loose ends/ });
    expect(loose).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(loose);
    expect(item('my:c1')).toBeInTheDocument();
  });
});

describe('BacklogPage view state and search', () => {
  it('climbs out of a zoom with ArrowLeft and focuses the branch it left', () => {
    page({ scopedGameId: 'g' });
    fireEvent.click(document.querySelector('[data-zoom="ser:chapter-vii"]')!);
    expect(screen.getByRole('navigation', { name: 'Breadcrumb' })).toBeInTheDocument();
    fireEvent.keyDown(screen.getByRole('tree', { name: 'Chapter VII in Genshin Impact' }), { key: 'ArrowLeft' });
    // One level up, on the branch just left.
    expect(item('ser:chapter-vii')).toHaveFocus();
    expect(item('ser:chapter-vii')).toHaveAttribute('tabindex', '0');
    // And on out to the top, focus still on a row of the tree.
    for (let step = 0; step < 3 && screen.queryByRole('navigation', { name: 'Breadcrumb' }); step += 1)
      fireEvent.keyDown(document.activeElement!, { key: 'ArrowLeft' });
    expect(screen.queryByRole('navigation', { name: 'Breadcrumb' })).toBeNull();
    expect(document.activeElement).toHaveAttribute('role', 'treeitem');
  });

  it('counts only the matching unfinished rows while searching, and offers Clear when nothing matches', () => {
    page({ scopedGameId: 'g' });
    const story = () => screen.getByRole('heading', { name: /^Story/ });
    const unfiltered = story().querySelector('.ws-section-count')!.textContent;
    const field = screen.getByRole('searchbox', { name: 'Search the backlog' });
    fireEvent.change(field, { target: { value: 'act6 part 2' } });
    const shown = within(screen.getByRole('tree', { name: 'Story in Genshin Impact' })).getAllByRole('treeitem');
    expect(story().querySelector('.ws-section-count')).toHaveTextContent(String(shown.length));
    expect(story().querySelector('.ws-section-count')!.textContent).not.toBe(unfiltered);

    fireEvent.click(screen.getByRole('button', { name: 'Hide done' }));
    fireEvent.change(field, { target: { value: 'no such quest anywhere' } });
    expect(screen.getByRole('status')).toHaveTextContent('Nothing matches “no such quest anywhere”');
    fireEvent.click(screen.getByRole('button', { name: 'Clear' }));
    const cleared = screen.getByRole('searchbox', { name: 'Search the backlog' });
    expect(cleared).toHaveValue('');
    expect(cleared).toHaveFocus();
    expect(screen.getByRole('button', { name: 'Hide done' })).toHaveAttribute('aria-pressed', 'false');
    expect(useUI.getState().backlogView).toMatchObject({
      lane: 'all',
      hideDone: false,
      newOnly: false,
      achMode: 'missable',
    });
    expect(story().querySelector('.ws-section-count')).toHaveTextContent(unfiltered!);
  });

  it('focuses the search with / unless a field already has the keys', () => {
    page({ scopedGameId: 'g' });
    const field = screen.getByRole('searchbox', { name: 'Search the backlog' });
    fireEvent.keyDown(document.body, { key: '/' });
    expect(field).toHaveFocus();
    field.blur();
    const other = document.createElement('input');
    document.body.append(other);
    other.focus();
    fireEvent.keyDown(other, { key: '/' });
    expect(other).toHaveFocus();
    other.remove();
  });

  it('keeps open branches, the lane and the filters when the page is left and opened again', () => {
    const first = page({ scopedGameId: 'g' });
    twisty('ser:chapter-vii');
    fireEvent.click(screen.getByRole('button', { name: 'New this patch' }));
    fireEvent.click(screen.getByRole('button', { name: 'New this patch' }));
    fireEvent.click(screen.getByRole('button', { name: 'Hide done' }));
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search the backlog' }), { target: { value: 'act5' } });
    first.unmount();

    page({ scopedGameId: 'g' });
    expect(screen.getByRole('button', { name: 'Hide done' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'New this patch' })).toHaveAttribute('aria-pressed', 'false');
    expect(item('ser:chapter-vii')).toHaveAttribute('aria-expanded', 'true');
    expect(item('archon-ch7-act5')).toBeInTheDocument();
    // The search is the one thing that starts afresh.
    expect(screen.getByRole('searchbox', { name: 'Search the backlog' })).toHaveValue('');
  });
});

describe('BacklogPage presets', () => {
  it('lists unfinished events ending within 14 days, soonest first', () => {
    page({ initialPreset: 'ending-soon', scopedGameId: 'g' });
    const list = screen.getByRole('list', { name: 'Ending soon' });
    const names = [...list.querySelectorAll('[data-event-id]')].map((row) => row.getAttribute('data-event-id'));
    expect(names).toEqual(['flag', 'ley', 'abyss']);
  });

  it('groups open deadlines by day, and ticks one done', () => {
    page({ initialPreset: 'deadline', scopedGameId: 'g' });
    expect(document.querySelectorAll('.backlog-day')).toHaveLength(4);
    expect(document.querySelector('[data-event-id="hour"]')).toBeInTheDocument();
    expect(document.querySelector('[data-event-id="finished"]')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Mark The Grand Defense done' }));
    const state = useApp.getState().state;
    expect(state.questMarks.find((row) => row.id === 'g|ev:genshin:21969')?.state).toBe('done');
    expect(document.querySelector('[data-event-id="flag"]')).toBeNull();
  });

  it('shows the notes that hang on no node', () => {
    page({ initialPreset: 'notes', scopedGameId: 'g' });
    expect(screen.getByText('Loose thought')).toBeInTheDocument();
    expect(screen.queryByText('On Hour of Ruin')).toBeNull();
  });

  it('writes a new note for the game in scope right there', () => {
    page({ initialPreset: 'notes', scopedGameId: 'g' });
    const before = useApp.getState().state.notes.length;
    fireEvent.click(screen.getByRole('button', { name: 'New note' }));
    const notes = useApp.getState().state.notes;
    expect(notes).toHaveLength(before + 1);
    expect(notes.at(-1)).toMatchObject({ gameId: 'g' });
    // It opens for writing in place, not on another page.
    expect(screen.getAllByRole('textbox').length).toBeGreaterThan(0);
  });

  it('lets a controlled view change through its owner', () => {
    const change = vi.fn();
    page({ preset: 'deadline', onPresetChange: change, scopedGameId: 'g' });
    expect(document.querySelectorAll('.backlog-day').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('radio', { name: 'Notes' }));
    expect(change).toHaveBeenCalledWith('notes');
    // Still the owner's choice until it changes it.
    expect(document.querySelectorAll('.backlog-day').length).toBeGreaterThan(0);
  });
});

describe('BacklogPage hosted by the app', () => {
  it('opens on a row sent from elsewhere: its branch expanded and the row selected', () => {
    const handled = vi.fn();
    page({ scopedGameId: 'g', focusRef: 'archon-ch7-act6|2', onFocusHandled: handled });
    expect(item('archon-ch7-act6|2')).toBeInTheDocument();
    expect(item('ser:chapter-vii')).toHaveAttribute('aria-expanded', 'true');
    const details = screen.getByRole('complementary', { name: 'Details' });
    expect(within(details).getByRole('heading', { name: 'archon-ch7-act6 part 2' })).toBeInTheDocument();
    expect(handled).toHaveBeenCalledTimes(1);
  });

  it('lets go of a row that no longer exists', () => {
    const handled = vi.fn();
    page({ scopedGameId: 'g', focusRef: 'ev:id:nowhere', onFocusHandled: handled });
    expect(handled).toHaveBeenCalledTimes(1);
    expect(screen.getByText('Choose a row to see its details.')).toBeInTheDocument();
  });

  it('hands the drawer to the app and leaves G to it', () => {
    const openDrawer = vi.fn();
    page({ scopedGameId: 'g', onOpenDrawer: openDrawer });
    fireEvent.keyDown(window, { key: 'g' });
    expect(openDrawer).not.toHaveBeenCalled();
    expect(screen.queryByText('Resources of Genshin Impact')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Drawer' }));
    expect(openDrawer).toHaveBeenCalledWith('g');
  });
});

describe('BacklogPage scope and details', () => {
  it('shows the game strip when scoped and opens the drawer with G', async () => {
    const change = vi.fn();
    page({ scopedGameId: 'g', onScopeChange: change });
    expect(screen.getByRole('group', { name: 'Genshin Impact at a glance' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^Games shown: Genshin Impact/ })).toBeInTheDocument();
    fireEvent.keyDown(window, { key: 'g' });
    expect(await screen.findByText('Resources of Genshin Impact')).toBeInTheDocument();
  });

  it('has no strip with every game in scope', () => {
    page();
    expect(screen.queryByRole('group', { name: /at a glance/ })).toBeNull();
    expect(screen.getByRole('button', { name: 'Games shown: All games' })).toBeInTheDocument();
  });

  it('shows the selected row beside the tree on a wide screen', () => {
    page({ scopedGameId: 'g' });
    const details = screen.getByRole('complementary', { name: 'Details' });
    expect(within(details).getByText('Choose a row to see its details.')).toBeInTheDocument();
    twisty('ser:chapter-vii');
    fireEvent.click(item('archon-ch7-act5'));
    expect(within(details).getByRole('heading', { name: 'Hour of Ruin' })).toBeInTheDocument();
    expect(within(details).getByText('On Hour of Ruin')).toBeInTheDocument();
    expect(within(details).getByRole('button', { name: 'Open editor' })).toBeInTheDocument();
    fireEvent.click(within(details).getByRole('button', { name: 'Mark done' }));
    expect(useApp.getState().state.questMarks.find((row) => row.id === 'g|archon-ch7-act5')?.state).toBe('done');
  });

  it('opens the details in a sheet on a narrow screen', async () => {
    Object.defineProperty(window, 'innerWidth', { configurable: true, value: 400 });
    page({ scopedGameId: 'g' });
    expect(screen.queryByRole('complementary', { name: 'Details' })).toBeNull();
    fireEvent.click(item('ev:genshin:21969'));
    const sheet = await screen.findByRole('dialog');
    expect(within(sheet).getByText(/Ends in/)).toBeInTheDocument();
  });
});
