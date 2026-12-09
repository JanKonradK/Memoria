import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import {
  ACHIEVEMENT_GAMES,
  AchievementCatalogSchema,
  QuestCatalogSchema,
  TIER_A_FROM,
  TierAOverlaySchema,
  achievementState,
  emptyState,
  type AppState,
  type CatalogQuest,
} from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame } from '../../shared/test/helpers';
import { AchievementsView } from '../src/components/workspace/AchievementsView';
import { AchievementImportRow } from '../src/components/settings/AchievementImportRow';
import { TooltipProvider } from '../src/components/ui';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

const QUESTS = vi.hoisted((): CatalogQuest[] => [
  {
    id: 'archon-ch1-act1',
    kind: 'main',
    title: 'Act One',
    characters: [],
    requires: [],
    parts: [{ id: '1', title: 'Part one', characters: [] }],
  },
]);

const ACHIEVEMENTS = vi.hoisted(() => ({
  key: 'genshin',
  reviewed: '2026-12-06',
  tierAFrom: '7.3',
  skipped: 0,
  error: '',
  categories: ['Wonders of the World', 'Archon Quest'],
  achievements: [
    { id: '80091', title: 'Tales of Monstrous Madness', cat: 0, ver: '2.0', reward: 5 },
    { id: '80092', title: 'Hidden Wonder', cat: 0, ver: '2.1', reward: 10, hidden: true as const },
    {
      id: '84001',
      title: 'Outlander',
      cat: 1,
      ver: '1.0',
      reward: 10,
      quest: 'archon-ch1-act1',
      grant: 'auto' as const,
      conf: 'data' as const,
    },
    {
      id: '84005',
      title: 'Quiet Exit',
      cat: 1,
      ver: '7.3',
      quest: 'archon-ch1-act1',
      part: '1',
      grant: 'action' as const,
      conf: 'curated' as const,
      tip: 'Leave before the guard finishes talking.',
    },
  ],
}));

vi.mock('../src/data/achievement-catalogs', () => {
  const pick = (keys: (string | null | undefined)[]) => (keys.includes('genshin') ? { genshin: ACHIEVEMENTS } : {});
  return {
    useAchievementCatalogs: pick,
    useAchievementCatalog: (key: string | null) => (key === 'genshin' ? ACHIEVEMENTS : null),
    loadAchievementCatalog: async () => ACHIEVEMENTS,
    cachedAchievementCatalog: () => ACHIEVEMENTS,
  };
});

vi.mock('../src/data/quest-catalogs', async () => {
  const { catalogLine } = await import('@memoria/shared');
  const loaded = {
    key: 'genshin',
    quests: QUESTS,
    lines: QUESTS.map(catalogLine),
    reviewed: '2026-12-01',
    skipped: 0,
    error: '',
  };
  return {
    useQuestCatalogs: (keys: (string | null)[]) => (keys.includes('genshin') ? { genshin: loaded } : {}),
    useQuestCatalog: (key: string | null) => (key === 'genshin' ? loaded : null),
    loadQuestCatalog: async () => loaded,
  };
});

const NOW = Date.UTC(2026, 11, 8, 12);
const genshin = makeGame({ id: 'g', name: 'Genshin Impact', short: 'GI', presetKey: 'genshin', sort: 0 });
const nikke = makeGame({ id: 'n', name: 'NIKKE', short: 'NK', presetKey: 'nikke', sort: 1 });

function seed(over: Partial<AppState> = {}): void {
  useApp.setState({ loaded: true, state: { ...emptyState(), games: [genshin, nikke], ...over } });
}

function view(props: Partial<Parameters<typeof AchievementsView>[0]> = {}) {
  return render(
    <TooltipProvider>
      <AchievementsView games={useApp.getState().state.games} now={NOW} {...props} />
    </TooltipProvider>,
  );
}

const row = (id: string) => document.querySelector<HTMLElement>(`[data-ach="${id}"]`);
const openCategory = (name: string) => fireEvent.click(screen.getByRole('button', { name: new RegExp(`^${name}`) }));

beforeEach(() => {
  seed();
  useUI.setState({ undoNotice: null, previewStoreLocks: false });
});

describe('AchievementsView', () => {
  it('shows each game with its count, coverage note and collapsed categories', () => {
    view();
    expect(screen.getByRole('heading', { name: /Genshin Impact/ })).toBeInTheDocument();
    expect(screen.queryByText('NIKKE')).not.toBeInTheDocument();
    expect(screen.getByRole('meter', { name: 'Genshin Impact achievements' })).toHaveAttribute(
      'aria-valuetext',
      '0 of 4 done',
    );
    expect(screen.getByText('Missables reviewed from v7.3 onward')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^Wonders of the World/ })).toHaveAttribute('aria-expanded', 'false');
    expect(row('80091')).toBeNull();
    openCategory('Wonders of the World');
    expect(row('80091')).toHaveTextContent('Tales of Monstrous Madness');
    expect(within(row('80092')!).getByText('Hidden')).toBeInTheDocument();
    expect(within(row('80091')!).getByText('+5')).toBeInTheDocument();
  });

  it('ticks an achievement into the ledger, with Undo', async () => {
    view();
    openCategory('Wonders of the World');
    await act(async () => {
      fireEvent.click(screen.getByRole('checkbox', { name: 'Tales of Monstrous Madness done' }));
    });
    expect(achievementState(useApp.getState().state, 'g', '80091')).toBe('done');
    expect(screen.getByRole('checkbox', { name: 'Tales of Monstrous Madness done' })).toHaveAttribute(
      'aria-checked',
      'true',
    );
    const notice = useUI.getState().undoNotice!;
    expect(notice.text).toBe('Tales of Monstrous Madness done');
    act(() => notice.undo());
    expect(achievementState(useApp.getState().state, 'g', '80091')).toBeNull();
  });

  it('reads an auto achievement done via its finished quest, without writing it', () => {
    seed({
      questMarks: [{ id: 'g|archon-ch1-act1', gameId: 'g', questId: 'archon-ch1-act1', state: 'done', updatedAt: 1 }],
    });
    view();
    openCategory('Archon Quest');
    expect(within(row('84001')!).getByRole('button', { name: 'Done via Act One' })).toHaveAttribute(
      'aria-haspopup',
      'dialog',
    );
    expect(within(row('84001')!).getByText('via Act One')).toBeInTheDocument();
    expect(row('84001')).toHaveAttribute('data-derived', 'quest');
    expect(useApp.getState().state.achievementLedgers).toEqual([]);
    expect(screen.getByRole('meter')).toHaveAttribute('aria-valuetext', '1 of 4 done');
  });

  describe('the derived-done "via" popover', () => {
    const doneQuest = () =>
      seed({
        questMarks: [{ id: 'g|archon-ch1-act1', gameId: 'g', questId: 'archon-ch1-act1', state: 'done', updatedAt: 1 }],
      });
    const openPopover = () => {
      view();
      openCategory('Archon Quest');
      fireEvent.click(within(row('84001')!).getByRole('button', { name: 'Done via Act One' }));
      return screen.getByRole('dialog', { name: 'Outlander: done via Act One' });
    };

    it('explains the tick and opens its quest in Backlog', () => {
      doneQuest();
      const openBacklog = vi.fn();
      const original = useUI.getState().openBacklog;
      useUI.setState({ openBacklog });
      try {
        const dialog = openPopover();
        expect(within(dialog).getByText('Done via Act One')).toBeInTheDocument();
        fireEvent.click(within(dialog).getByRole('button', { name: 'Open Act One' }));
        expect(openBacklog).toHaveBeenCalledWith({ gameId: 'g', preset: 'all', focusRef: 'archon-ch1-act1' });
        expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      } finally {
        useUI.setState({ openBacklog: original });
      }
    });

    it('marks it partly done with its own mark, with Undo', () => {
      doneQuest();
      const dialog = openPopover();
      act(() => fireEvent.click(within(dialog).getByRole('button', { name: 'Mark partial' })));
      expect(achievementState(useApp.getState().state, 'g', '84001')).toBe('partial');
      expect(row('84001')).not.toHaveAttribute('data-derived');
      expect(within(row('84001')!).getByText('Partly')).toBeInTheDocument();
      // Its own status on the row, a half tick, and one pill: the reward moves to the facts line.
      expect(row('84001')).toHaveAttribute('data-status', 'partial');
      expect(row('84001')!.querySelector('.ws-row-trailing')!.children).toHaveLength(1);
      expect(row('84001')!.querySelector('.ws-row-meta')).toHaveTextContent('v1.0 · +10');
      expect(within(row('84001')!).queryByText(/^via /)).toBeNull();
      expect(useUI.getState().undoNotice?.text).toBe('Outlander partly done');
      act(() => useUI.getState().undoNotice!.undo());
      expect(achievementState(useApp.getState().state, 'g', '84001')).toBeNull();
      expect(row('84001')).toHaveAttribute('data-derived', 'quest');
    });

    it('skips it', () => {
      doneQuest();
      const dialog = openPopover();
      act(() => fireEvent.click(within(dialog).getByRole('button', { name: 'Skip' })));
      expect(achievementState(useApp.getState().state, 'g', '84001')).toBe('skipped');
      expect(within(row('84001')!).getByText('Skipped')).toBeInTheDocument();
      expect(useUI.getState().undoNotice?.text).toBe('Outlander skipped');
    });
  });

  it('pills a Tier A missable and shows its tip', () => {
    view();
    openCategory('Archon Quest');
    const missable = row('84005')!;
    expect(within(missable).getByText('★ missable')).toBeInTheDocument();
    expect(missable).toHaveTextContent('v7.3 · Leave before the guard finishes talking.');
    expect(within(row('84001')!).queryByText('★ missable')).not.toBeInTheDocument();
    // A missable is never derived from its quest: it needs the extra action.
    expect(within(missable).getByRole('checkbox', { name: 'Quiet Exit done' })).toBeInTheDocument();
  });

  it('searches, opening the categories that match, and hides done ones', async () => {
    view();
    fireEvent.change(screen.getByRole('searchbox', { name: 'Search achievements' }), { target: { value: 'madness' } });
    await waitFor(() => expect(row('80091')).not.toBeNull());
    expect(row('80092')).toBeNull();
    expect(screen.queryByRole('button', { name: /^Archon Quest/ })).not.toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByRole('checkbox', { name: 'Tales of Monstrous Madness done' }));
    });
    fireEvent.click(screen.getByRole('button', { name: 'Hide done' }));
    expect(screen.getByRole('button', { name: 'Hide done' })).toHaveAttribute('aria-pressed', 'true');
    expect(row('80091')).toBeNull();
    expect(screen.getByText('Nothing matches.')).toBeInTheDocument();
  });

  it('offers the import and explains when no game in scope has achievements', () => {
    const onOpenImport = vi.fn();
    const { unmount } = view({ onOpenImport });
    fireEvent.click(screen.getByRole('button', { name: 'Import…' }));
    expect(onOpenImport).toHaveBeenCalledOnce();
    unmount();
    view({ scopedGame: nikke });
    expect(screen.getByText(/Achievements are listed for Genshin Impact/)).toBeInTheDocument();
  });
});

describe('AchievementImportRow', () => {
  const choose = async (name: string, text: string) => {
    const input = document.querySelector<HTMLInputElement>('input[type="file"]')!;
    await act(async () => {
      fireEvent.change(input, { target: { files: [new File([text], name, { type: 'application/json' })] } });
    });
  };

  it('previews, applies with Undo, lists unknown ids and offers implied quests', async () => {
    seed({
      achievementLedgers: [{ id: 'ach:g', gameId: 'g', e: { '80092': [1, 5, 0, 'dev'] }, updatedAt: 1 }],
    });
    render(<AchievementImportRow />);
    await choose(
      'uiaf.json',
      JSON.stringify({
        info: { uiaf_version: 'v1.1' },
        list: [
          { id: 80091, status: 2 },
          { id: 80092, status: 3 },
          { id: 84001, status: 2 },
          { id: 99999, status: 2 },
          { id: 80093, status: 1 },
        ],
      }),
    );
    await screen.findByText(/UIAF · 2 new · 1 already done · 1 unknown ID/);
    fireEvent.click(screen.getByRole('button', { name: 'Show unknown IDs' }));
    expect(screen.getByText('99999')).toBeInTheDocument();
    expect(screen.queryByText(/imply/)).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Apply 2 achievements' }));
    expect(achievementState(useApp.getState().state, 'g', '80091')).toBe('done');
    expect(achievementState(useApp.getState().state, 'g', '84001')).toBe('done');
    expect(achievementState(useApp.getState().state, 'g', '99999')).toBeNull();
    expect(useUI.getState().undoNotice?.text).toBe('2 achievements imported');

    expect(screen.getByText('1 imported achievement implies 1 quest done')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Mark 1 quest' }));
    expect(useApp.getState().state.questMarks).toEqual([
      expect.objectContaining({ id: 'g|archon-ch1-act1', state: 'done' }),
    ]);
    expect(useUI.getState().undoNotice?.text).toBe('1 quest marked done');
    act(() => useUI.getState().undoNotice!.undo());
    expect(useApp.getState().state.questMarks.filter((mark) => !mark.deleted)).toEqual([]);
  });

  it('shows a clear error for a file it cannot read', async () => {
    render(<AchievementImportRow />);
    await choose('bad.json', '{oops');
    expect(await screen.findByRole('alert')).toHaveTextContent('This file is not valid JSON.');
  });

  it('shows the Pro badge and hint while Preview Store locks is on', () => {
    useUI.setState({ previewStoreLocks: true });
    render(<AchievementImportRow />);
    expect(screen.getByText('Pro')).toBeInTheDocument();
    expect(document.querySelector('input[type="file"]')).toBeNull();
  });
});

describe('bundled catalogs', () => {
  const data = join(import.meta.dirname, '..', 'src', 'data');
  for (const game of ACHIEVEMENT_GAMES) {
    it(`${game}: valid, under budget, and every quest link resolves`, () => {
      const text = readFileSync(join(data, 'achievements', `${game}.json`), 'utf8');
      expect(Buffer.byteLength(text)).toBeLessThan(400 * 1024);
      const catalog = AchievementCatalogSchema.parse(JSON.parse(text));
      expect(catalog.game).toBe(game);
      expect(catalog.tierAFrom).toBe(TIER_A_FROM[game]);
      expect(catalog.achievements.length).toBeGreaterThan(500);
      const quests = QuestCatalogSchema.parse(JSON.parse(readFileSync(join(data, 'quests', `${game}.json`), 'utf8')));
      const parts = new Map(quests.quests.map((quest) => [quest.id, new Set(quest.parts.map((part) => part.id))]));
      const broken = catalog.achievements.filter(
        (ach) =>
          ach.quest != null && !(parts.get(ach.quest) && (ach.part == null || parts.get(ach.quest)!.has(ach.part))),
      );
      expect(broken).toEqual([]);
      // Facts only: tips ship from the hand-curated Tier A overlay alone.
      const overlay = TierAOverlaySchema.parse(
        JSON.parse(readFileSync(join(data, 'achievements', 'tier-a.json'), 'utf8')),
      ).games[game];
      const curated = new Set(overlay.map((entry) => entry.id));
      expect(
        catalog.achievements.filter((ach) => (ach.tip != null || ach.conf === 'curated') !== curated.has(ach.id)),
      ).toEqual([]);
    });
  }
});
