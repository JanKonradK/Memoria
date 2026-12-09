import { act, fireEvent, render, screen, within } from '@testing-library/react';
import {
  emptyState,
  type AppState,
  type CatalogQuest,
  type GameEvent,
  type LinkIndex,
  type QuestMark,
} from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame } from '../../shared/test/helpers';
import { BacklogPage } from '../src/components/Backlog';
import { NextInStory } from '../src/components/today/NextInStory';
import { TreeList, type TreeListRow } from '../src/components/workspace/TreeList';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { DEFAULT_BACKLOG_VIEW, useUI } from '../src/ui-store';

vi.mock('../src/components/workspace/DrawerResources', () => ({ DrawerResources: () => null }));
vi.mock('../src/components/game-tabs/GamePulls', () => ({ GamePulls: () => null }));
vi.mock('../src/components/GameCodes', () => ({ GameCodes: () => null }));
vi.mock('../src/components/game-tabs/GameNews', () => ({ GameNews: () => null }));

// A main-story chain of three acts across two versions, plus two world quests in a region.
const CATALOG = vi.hoisted((): CatalogQuest[] => {
  const quest = (id: string, title: string, over: Partial<CatalogQuest> = {}, parts = 2): CatalogQuest => ({
    id,
    kind: 'main',
    series: 'Chapter VII',
    title,
    characters: [],
    requires: [],
    parts: Array.from({ length: parts }, (_, i) => ({ id: String(i + 1), title: `${title} ${i + 1}`, characters: [] })),
    ...over,
  });
  return [
    quest('archon-ch7-act4', 'Act Four', { version: '7.1' }),
    quest('archon-ch7-act5', 'Hour of Ruin', { version: '7.2', requires: ['archon-ch7-act4'] }),
    quest('archon-ch7-act6', 'A Yesterday Sent From Beyond', { version: '7.3', requires: ['archon-ch7-act5'] }),
    quest('wq-a', 'World A', { kind: 'world', series: 'Nod-Krai Tales', region: 'Nod-Krai', version: '6.0' }, 1),
    quest('wq-b', 'World B', { kind: 'world', series: 'Nod-Krai Tales', region: 'Nod-Krai', version: '7.2' }, 1),
  ];
});
vi.mock('../src/data/quest-catalogs', () => {
  const loaded = { key: 'genshin', quests: CATALOG, lines: [], reviewed: '2026-12-01', skipped: 0, error: '' };
  return {
    useQuestCatalogs: (keys: (string | null)[]) => (keys.includes('genshin') ? { genshin: loaded } : {}),
    useQuestCatalog: (key: string | null) => (key === 'genshin' ? loaded : null),
    loadQuestCatalog: async () => loaded,
  };
});
const LINKS = vi.hoisted((): LinkIndex => ({
  v: 1,
  r: 'test',
  q: { 'archon-ch7-act5': [2, 1], 'archon-ch7-act6': [3, 2] },
  f: {},
  e: {},
  tierAFrom: '7.3',
}));
vi.mock('../src/data/link-indexes', () => ({
  getLinkIndex: (key: string | null | undefined) => (key === 'genshin' ? LINKS : null),
}));

const NOW = Date.UTC(2026, 11, 8, 12);
const DAY = 86_400_000;
const genshin = makeGame({ id: 'g', name: 'Genshin Impact', short: 'GI', presetKey: 'genshin', sort: 0 });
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
  useApp.setState({ loaded: true, state: { ...emptyState(), games: [genshin], ...over } });
}
const page = () =>
  render(
    <TooltipProvider>
      <BacklogPage now={NOW} scopedGameId="g" />
    </TooltipProvider>,
  );
const item = (ref: string) => document.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`)!;
const live = () =>
  useApp
    .getState()
    .state.questMarks.filter((row) => !row.deleted)
    .map((row) => `${row.id}=${row.state}`)
    .sort();
const details = () => screen.getByRole('complementary', { name: 'Details' });

beforeEach(() => {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1024 });
  useUI.setState({
    undoNotice: null,
    showMiliastra: false,
    storyCatchUpDismissed: {},
    backlogView: DEFAULT_BACKLOG_VIEW,
  });
  seed();
});

describe('first-run Story card', () => {
  it('marks the picked act and everything it needs in one bulk write, with Undo', () => {
    const dispatch = vi.spyOn(useApp.getState(), 'dispatchAction');
    page();
    const card = screen.getByRole('region', { name: 'Where are you in Genshin Impact?' });
    // Only main-story acts are offered.
    const select = within(card).getByRole('combobox', { name: 'Last finished act' });
    fireEvent.click(select);
    expect(screen.getAllByRole('option').map((option) => option.textContent)).toEqual([
      'Chapter VII · Act Four',
      'Chapter VII · Hour of Ruin',
      'Chapter VII · A Yesterday Sent From Beyond',
    ]);
    fireEvent.click(screen.getByRole('option', { name: 'Chapter VII · Hour of Ruin' }));
    fireEvent.click(within(card).getByRole('button', { name: 'Mark up to here' }));
    expect(live()).toEqual(['g|archon-ch7-act4=done', 'g|archon-ch7-act5=done']);
    expect(dispatch).toHaveBeenCalledWith(
      {
        kind: 'track.markMany',
        gameId: 'g',
        marks: [
          { ref: 'archon-ch7-act4', state: 'done' },
          { ref: 'archon-ch7-act5', state: 'done' },
        ],
      },
      { via: 'bulk' },
    );
    dispatch.mockRestore();
    // Once the story has a mark, the card is gone; Undo brings both back to nothing.
    expect(screen.queryByRole('region', { name: /Where are you in/ })).toBeNull();
    const notice = useUI.getState().undoNotice!;
    expect(notice.text).toBe('Marked 2 acts done');
    act(() => notice.undo());
    expect(live()).toEqual([]);
  });

  it('skips for good on this device, and opens the importer', () => {
    page();
    const card = screen.getByRole('region', { name: 'Where are you in Genshin Impact?' });
    fireEvent.click(within(card).getByRole('button', { name: 'Import achievements' }));
    expect(useUI.getState()).toMatchObject({ tab: 'settings', settingsSection: 'data' });
    fireEvent.click(within(card).getByRole('button', { name: 'Skip' }));
    expect(useUI.getState().storyCatchUpDismissed).toEqual({ g: true });
    expect(screen.queryByRole('region', { name: /Where are you in/ })).toBeNull();
  });

  it('stays away once any story mark exists', () => {
    seed({ questMarks: [mark('wq-a|1', 'partial')] });
    page();
    expect(screen.queryByRole('region', { name: /Where are you in/ })).toBeNull();
  });
});

describe('earlier-acts closure after a tick', () => {
  it('offers the unfinished earlier acts without blocking the tick, and marks them in one write', () => {
    useUI.setState({ storyCatchUpDismissed: { g: true } });
    page();
    fireEvent.click(item('ser:chapter-vii').querySelector('.ws-tree-twisty')!);
    act(() => {
      fireEvent.click(item('archon-ch7-act6').querySelector('.ws-tree-tick')!);
    });
    // The tick itself landed straight away.
    expect(live()).toEqual(['g|archon-ch7-act6=done']);
    const prompt = screen.getByRole('region', { name: 'Earlier acts' });
    expect(prompt).toHaveTextContent('A Yesterday Sent From Beyond comes after 2 acts not marked done.');
    fireEvent.click(within(prompt).getByRole('button', { name: 'Show' }));
    const list = within(prompt).getByRole('list', { name: 'Earlier acts not marked done' });
    expect(
      within(list)
        .getAllByRole('listitem')
        .map((row) => row.textContent),
    ).toEqual(['Act Four · v7.1', 'Hour of Ruin · v7.2']);
    fireEvent.click(within(prompt).getByRole('button', { name: 'Mark 2 earlier acts' }));
    expect(live()).toEqual(['g|archon-ch7-act4=done', 'g|archon-ch7-act5=done', 'g|archon-ch7-act6=done']);
    expect(screen.queryByRole('region', { name: 'Earlier acts' })).toBeNull();
    const notice = useUI.getState().undoNotice!;
    expect(notice.text).toBe('Marked 2 earlier acts done');
    act(() => notice.undo());
    expect(live()).toEqual(['g|archon-ch7-act6=done']);
  });

  it('says nothing when the earlier acts are done, and Not now dismisses', () => {
    useUI.setState({ storyCatchUpDismissed: { g: true } });
    seed({ questMarks: [mark('archon-ch7-act4')] });
    page();
    fireEvent.click(item('ser:chapter-vii').querySelector('.ws-tree-twisty')!);
    act(() => {
      fireEvent.click(item('archon-ch7-act5').querySelector('.ws-tree-tick')!);
    });
    expect(screen.queryByRole('region', { name: 'Earlier acts' })).toBeNull();
    act(() => {
      fireEvent.click(item('archon-ch7-act5').querySelector('.ws-tree-tick')!);
    });
    act(() => {
      fireEvent.click(item('archon-ch7-act4').querySelector('.ws-tree-tick')!);
    });
    act(() => {
      fireEvent.click(item('archon-ch7-act6').querySelector('.ws-tree-tick')!);
    });
    const prompt = screen.getByRole('region', { name: 'Earlier acts' });
    fireEvent.click(within(prompt).getByRole('button', { name: 'Not now' }));
    expect(screen.queryByRole('region', { name: 'Earlier acts' })).toBeNull();
    expect(live()).toEqual(['g|archon-ch7-act6=done']);
  });
});

describe('Catch up… on the Story lane', () => {
  it('marks everything before a version, with a live count', () => {
    seed({ questMarks: [mark('archon-ch7-act4', 'skipped')] });
    page();
    fireEvent.click(screen.getByRole('button', { name: 'Catch up…' }));
    const panel = screen.getByRole('dialog', { name: 'Catch up Genshin Impact' });
    const version = within(panel).getByRole('combobox', { name: 'Everything before version' });
    fireEvent.click(version);
    expect(screen.getAllByRole('option').map((option) => option.textContent)).toEqual(['6.0', '7.1', '7.2', '7.3']);
    fireEvent.click(screen.getByRole('option', { name: '7.3' }));
    // Before 7.3: act 5 and both world quests are open; act 4 was skipped.
    expect(within(panel).getByRole('button', { name: 'Mark 3 quests' })).toBeEnabled();
    fireEvent.click(version);
    fireEvent.click(screen.getByRole('option', { name: '6.0' }));
    expect(within(panel).getByRole('button', { name: 'Mark 0 quests' })).toBeDisabled();
    fireEvent.click(version);
    fireEvent.click(screen.getByRole('option', { name: '7.2' }));
    expect(within(panel).getByText('1 unfinished quest')).toBeInTheDocument();
    fireEvent.click(within(panel).getByRole('button', { name: 'Mark 1 quest' }));
    expect(live()).toEqual(['g|archon-ch7-act4=skipped', 'g|wq-a=done']);
    expect(screen.queryByRole('dialog', { name: 'Catch up Genshin Impact' })).toBeNull();
    expect(useUI.getState().undoNotice?.text).toBe('Marked 1 quest done');
  });

  it('marks a whole series or region', () => {
    seed({ questMarks: [mark('wq-b')] });
    page();
    fireEvent.click(screen.getByRole('button', { name: 'Catch up…' }));
    const panel = screen.getByRole('dialog', { name: 'Catch up Genshin Impact' });
    const step = within(panel).getByRole('group', { name: 'By series or region' });
    // Series first, in catalog order: Chapter VII's three acts are open.
    expect(within(step).getByRole('button', { name: 'Mark 3 quests' })).toBeInTheDocument();
    fireEvent.click(within(step).getByRole('combobox'));
    fireEvent.click(screen.getByRole('option', { name: 'Nod-Krai' }));
    expect(within(step).getByText('1 unfinished quest')).toBeInTheDocument();
    fireEvent.click(within(step).getByRole('button', { name: 'Mark 1 quest' }));
    expect(live()).toEqual(['g|wq-a=done', 'g|wq-b=done']);
    act(() => useUI.getState().undoNotice!.undo());
    expect(live()).toEqual(['g|wq-b=done']);
  });
});

describe('Tier A missables and the derived "via" popover', () => {
  it('pins ★ missable on unfinished rows even with trophies Off, never on finished ones', () => {
    useUI.setState({ storyCatchUpDismissed: { g: true } });
    seed({ questMarks: [mark('archon-ch7-act5')] });
    page();
    fireEvent.click(screen.getByRole('combobox', { name: 'Tree achievements' }));
    fireEvent.click(screen.getByRole('option', { name: 'Off' }));
    fireEvent.click(item('ser:chapter-vii').querySelector('.ws-tree-twisty')!);
    const act6 = item('archon-ch7-act6');
    expect(act6.querySelector('[data-missable="2"]')).toHaveTextContent('★ missable');
    expect(act6).toHaveTextContent(', has missable achievement');
    expect(act6.textContent).not.toContain('🏆');
    expect(item('archon-ch7-act5').querySelector('[data-missable]')).toBeNull();
    expect(act6.querySelector('button')).toBeNull();
  });

  it('is honest about unreviewed versions in the peek, parts inheriting their quest', () => {
    useUI.setState({ storyCatchUpDismissed: { g: true } });
    page();
    fireEvent.click(item('ser:chapter-vii').querySelector('.ws-tree-twisty')!);
    fireEvent.click(item('archon-ch7-act5'));
    expect(within(details()).getByText('Missables not reviewed (reviewed from v7.3 onward)')).toBeInTheDocument();
    fireEvent.click(item('archon-ch7-act6'));
    expect(within(details()).queryByText(/Missables not reviewed/)).toBeNull();
    expect(details().querySelector('[data-tier-a="missable"]')).toHaveTextContent('★ 2 missable achievements here');
    fireEvent.click(item('archon-ch7-act6').querySelector('.ws-tree-twisty')!);
    fireEvent.click(item('archon-ch7-act6|1'));
    expect(details().querySelector('[data-tier-a="missable"]')).toBeInTheDocument();
  });

  it('opens Done via on a derived row: jump, mark partial or skip, each with Undo', () => {
    useUI.setState({ storyCatchUpDismissed: { g: true } });
    seed({
      events: [event({ id: 'hour', name: 'Hour of Ruin reward', sourceKey: 'genshin:21970' })],
      questMarks: [mark('archon-ch7-act5|1')],
    });
    page();
    expect(item('ev:genshin:21970')).toHaveAttribute('data-derived', 'quest');
    fireEvent.click(item('ev:genshin:21970'));
    const trigger = within(details()).getByRole('button', { name: /Done via Hour of Ruin 1/ });
    expect(trigger.querySelector('.ws-tree-derived svg')).not.toBeNull();
    fireEvent.click(trigger);
    const panel = screen.getByRole('dialog', { name: 'Done via Hour of Ruin 1' });
    fireEvent.click(within(panel).getByRole('button', { name: 'Mark partial' }));
    expect(live()).toContain('g|ev:genshin:21970=partial');
    expect(useUI.getState().undoNotice?.text).toBe('Hour of Ruin reward marked partial');
    act(() => useUI.getState().undoNotice!.undo());
    expect(live()).not.toContain('g|ev:genshin:21970=partial');

    fireEvent.click(within(details()).getByRole('button', { name: /Done via/ }));
    fireEvent.click(within(screen.getByRole('dialog', { name: /Done via/ })).getByRole('button', { name: 'Skip' }));
    expect(live()).toContain('g|ev:genshin:21970=skipped');
    expect(useUI.getState().undoNotice?.text).toBe('Hour of Ruin reward skipped');
    act(() => useUI.getState().undoNotice!.undo());

    fireEvent.click(within(details()).getByRole('button', { name: /Done via/ }));
    fireEvent.click(
      within(screen.getByRole('dialog', { name: /Done via/ })).getByRole('button', { name: 'Open Hour of Ruin 1' }),
    );
    expect(details()).toHaveAttribute('aria-label', 'Details');
    expect(details().querySelector('[data-peek="archon-ch7-act5|1"]')).toBeInTheDocument();
  });

  it('draws the row pill from TreeListRow.missableCount', () => {
    const row = (over: Partial<TreeListRow>): TreeListRow => ({
      ref: 'r',
      kind: 'quest',
      title: 'Row',
      indent: 0,
      hasChildren: false,
      expanded: false,
      status: 'todo',
      ...over,
    });
    render(
      <TreeList
        label="Rows"
        rows={[
          row({ ref: 'a', missableCount: 1 }),
          row({ ref: 'b', missableCount: 1, status: 'skipped' }),
          row({ ref: 'c', missableCount: 0 }),
        ]}
        onTick={() => {}}
        onToggleExpand={() => {}}
        onZoom={() => {}}
      />,
    );
    expect(item('a').querySelector('.ws-tree-missable')).toHaveAttribute('aria-hidden', 'true');
    expect(item('b').querySelector('.ws-tree-missable')).toBeNull();
    expect(item('c').querySelector('.ws-tree-missable')).toBeNull();
  });
});

describe('Today and the Miliastra opt-in', () => {
  it('prefixes a missable leaf with ★ and says so to assistive tech', () => {
    render(
      <NextInStory
        now={NOW}
        rows={[
          {
            game: genshin,
            leaf: {
              ref: 'archon-ch7-act6|1',
              questId: 'archon-ch7-act6',
              partId: '1',
              title: 'Act six one',
              questTitle: 'A Yesterday Sent From Beyond',
              series: 'Chapter VII',
              reason: 'chain',
              missableCount: 2,
            },
          },
          {
            game: genshin,
            leaf: {
              ref: 'wq-a|1',
              questId: 'wq-a',
              partId: '1',
              title: 'Plain',
              questTitle: 'World A',
              series: null,
              reason: 'pinned',
            },
          },
        ]}
      />,
    );
    const missable = document.querySelector('[data-story-ref="archon-ch7-act6|1"]')!;
    expect(missable.querySelector('[data-missable="2"]')).toHaveTextContent('★');
    expect(missable).toHaveTextContent('Act six one, has missable achievement');
    expect(document.querySelector('[data-story-ref="wq-a|1"] [data-missable]')).toBeNull();
  });

  it('remembers the Miliastra lane, and keeps only whitelisted device preferences', () => {
    page();
    expect(screen.queryByRole('radio', { name: 'Miliastra' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('radio', { name: 'Miliastra' }));
    expect(useUI.getState().showMiliastra).toBe(true);
    const options = useUI.persist.getOptions();
    const saved = options.partialize!(useUI.getState()) as Record<string, unknown>;
    expect(saved).toMatchObject({ showMiliastra: true, storyCatchUpDismissed: {} });
    const merged = options.merge!(
      { showMiliastra: 'yes', storyCatchUpDismissed: { g: true, h: 'nope', [`${'x'.repeat(200)}`]: true } },
      useUI.getState(),
    );
    expect(merged.showMiliastra).toBe(false);
    expect(merged.storyCatchUpDismissed).toEqual({ g: true });
    expect(options.merge!({ showMiliastra: true }, useUI.getState()).showMiliastra).toBe(true);
  });
});
