import { useState } from 'react';
import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { emptyState, type AppState, type EnergyProjection } from '@memoria/shared';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { makeGame, makeResource } from '../../shared/test/helpers';
import { GameDrawer, useDrawerShortcut } from '../src/components/workspace/GameDrawer';
import { GameScopeChip } from '../src/components/workspace/GameScopeChip';
import { GameStrip, sameGameAccounts } from '../src/components/workspace/GameStrip';
import { TooltipProvider } from '../src/components/ui';
import { EnergyRow } from '../src/components/EnergyRow';
import { Sheet } from '../src/components/Sheet';
import { useApp } from '../src/store';

// The drawer's parts are the game page's own; here they only need to show which one is open.
vi.mock('../src/components/workspace/DrawerResources', () => ({
  DrawerResources: ({ game }: { game: { name: string } }) => <p>Resources of {game.name}</p>,
}));
vi.mock('../src/components/game-tabs/GamePulls', () => ({ GamePulls: () => <p>Pulls panel</p> }));
vi.mock('../src/components/GameCodes', () => ({ GameCodes: () => <p>Codes panel</p> }));
vi.mock('../src/components/game-tabs/GameNews', () => ({ GameNews: () => <p>News panel</p> }));

const NOW = Date.UTC(2026, 11, 6, 12);
const steady = { regenMinutes: 1_000_000, kind: 'regen' as const };
const genshin = makeGame({ id: 'genshin', name: 'Genshin Impact', presetKey: 'genshin', sort: 0 });
const genshinEu = makeGame({
  id: 'genshin-eu',
  name: 'Genshin Impact',
  presetKey: 'genshin',
  accountLabel: 'Alt',
  sort: 1,
});
const hsr = makeGame({ id: 'hsr', name: 'Star Rail', presetKey: 'hsr', sort: 2 });

function roster(): AppState {
  return {
    ...emptyState(),
    games: [genshin, genshinEu, hsr],
    resources: [
      makeResource({ id: 'tp', gameId: 'hsr', name: 'Trailblaze Power', cap: 240, reserveCap: 2400, ...steady }),
      makeResource({ id: 'resin', gameId: 'genshin', name: 'Original Resin', cap: 200, ...steady }),
    ],
    snapshots: [
      { id: 's-tp', resourceId: 'tp', value: 100, reserve: 500, takenAt: NOW },
      { id: 's-resin', resourceId: 'resin', value: 120, takenAt: NOW },
    ],
  };
}

beforeEach(() => {
  useApp.setState({ state: roster(), loaded: true });
});

describe('GameScopeChip', () => {
  it('reads All until a game is chosen, and lists every game to choose', async () => {
    const change = vi.fn();
    render(<GameScopeChip value={null} onChange={change} now={NOW} />);
    const trigger = screen.getByRole('button', { name: 'Games shown: All games' });
    expect(trigger).toHaveTextContent('All');
    fireEvent.keyDown(trigger, { key: 'Enter' });
    const menu = await screen.findByRole('menu');
    const items = within(menu).getAllByRole('menuitemradio');
    expect(items.map((item) => item.textContent)).toEqual([
      'All games',
      expect.stringContaining('Genshin Impact'),
      expect.stringContaining('Alt'),
      expect.stringContaining('Star Rail'),
    ]);
    expect(items[0]).toHaveAttribute('aria-checked', 'true');
    fireEvent.click(items[3]!);
    expect(change).toHaveBeenCalledWith('hsr');
  });

  it('names the chosen game with its account, and goes back to every game', async () => {
    const change = vi.fn();
    render(<GameScopeChip value="genshin-eu" onChange={change} now={NOW} />);
    const trigger = screen.getByRole('button', { name: /^Games shown: Genshin Impact, Alt/ });
    expect(trigger).toHaveTextContent('Genshin ImpactAlt');
    fireEvent.keyDown(trigger, { key: 'Enter' });
    const menu = await screen.findByRole('menu');
    fireEvent.click(within(menu).getByRole('menuitemradio', { name: 'All games' }));
    expect(change).toHaveBeenCalledWith(null);
  });
});

describe('GameStrip', () => {
  it('shows the energy, the reserve and the next reset', () => {
    render(
      <TooltipProvider>
        <GameStrip gameId="hsr" now={NOW} onOpenDrawer={vi.fn()} verdict={<span>Safe until 18:00</span>} />
      </TooltipProvider>,
    );
    const strip = screen.getByRole('group', { name: 'Star Rail at a glance' });
    expect(strip).toHaveTextContent('100/240');
    expect(strip).toHaveTextContent('+ 500');
    expect(within(strip).getByRole('meter', { name: 'Trailblaze Power' })).toHaveAttribute('aria-valuenow', '100');
    expect(strip).toHaveTextContent(/Reset \d+[mhd]/);
    expect(strip).toHaveTextContent('Safe until 18:00');
    // One account: nothing to switch.
    expect(within(strip).queryByRole('radiogroup')).not.toBeInTheDocument();
  });

  it('switches between accounts of the same game, and opens the drawer', () => {
    const open = vi.fn();
    const switchTo = vi.fn();
    render(
      <TooltipProvider>
        <GameStrip gameId="genshin" now={NOW} onOpenDrawer={open} onSwitchAccount={switchTo} />
      </TooltipProvider>,
    );
    expect(sameGameAccounts(genshin, [genshin, genshinEu, hsr]).map((game) => game.id)).toEqual([
      'genshin',
      'genshin-eu',
    ]);
    const accounts = screen.getByRole('radiogroup', { name: 'Account' });
    fireEvent.click(within(accounts).getByRole('radio', { name: 'Alt' }));
    expect(switchTo).toHaveBeenCalledWith('genshin-eu');
    const drawer = screen.getByRole('button', { name: 'Drawer' });
    expect(drawer).toHaveAttribute('aria-keyshortcuts', 'G');
    fireEvent.click(drawer);
    expect(open).toHaveBeenCalledOnce();
  });

  it('shows nothing for a game that is gone', () => {
    const { container } = render(<GameStrip gameId="missing" now={NOW} onOpenDrawer={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe('GameDrawer', () => {
  it('opens on Resources and moves between its three parts', async () => {
    render(<GameDrawer gameId="hsr" open onClose={vi.fn()} now={NOW} />);
    const dialog = await screen.findByRole('dialog', { name: 'Star Rail' });
    const parts = within(dialog).getByRole('radiogroup', { name: 'Star Rail drawer' });
    expect(
      within(parts)
        .getAllByRole('radio')
        .map((radio) => radio.textContent),
    ).toEqual(['Resources', 'Pulls', 'Codes & news']);
    expect(await within(dialog).findByText('Resources of Star Rail')).toBeInTheDocument();
    fireEvent.click(within(parts).getByRole('radio', { name: 'Pulls' }));
    expect(await within(dialog).findByText('Pulls panel')).toBeInTheDocument();
    expect(within(dialog).queryByText('Resources of Star Rail')).not.toBeInTheDocument();
    fireEvent.click(within(parts).getByRole('radio', { name: 'Codes & news' }));
    expect(await within(dialog).findByText('Codes panel')).toBeInTheDocument();
    expect(within(dialog).getByText('News panel')).toBeInTheDocument();
  });

  it('follows its owner when the part is controlled', async () => {
    const change = vi.fn();
    render(<GameDrawer gameId="hsr" open onClose={vi.fn()} now={NOW} section="pulls" onSectionChange={change} />);
    const dialog = await screen.findByRole('dialog');
    expect(await within(dialog).findByText('Pulls panel')).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('radio', { name: 'Codes & news' }));
    expect(change).toHaveBeenCalledWith('codes');
    expect(within(dialog).getByText('Pulls panel')).toBeInTheDocument();
  });

  it('closes on Escape', async () => {
    const close = vi.fn();
    render(<GameDrawer gameId="hsr" open onClose={close} now={NOW} />);
    const dialog = await screen.findByRole('dialog');
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(close).toHaveBeenCalledOnce();
  });

  it('renders nothing without a live game', () => {
    render(<GameDrawer gameId="missing" open onClose={vi.fn()} now={NOW} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('a value field in the drawer', () => {
  const projection: EnergyProjection = {
    value: 100,
    precise: 100,
    isFull: false,
    fullAt: null,
    msToFull: null,
    overflow: 0,
    hasSnapshot: true,
    reserve: null,
    reserveFullAt: null,
  };

  it('takes Escape to revert its draft, and leaves the drawer open', async () => {
    const close = vi.fn();
    const commit = vi.fn();
    const resource = roster().resources.find((item) => item.id === 'resin')!;
    render(
      <TooltipProvider>
        <Sheet open onClose={close} title="Genshin Impact">
          <EnergyRow res={resource} color="#fff" proj={projection} now={NOW} localTz="UTC" onCommit={commit} />
        </Sheet>
      </TooltipProvider>,
    );
    const dialog = await screen.findByRole('dialog', { name: 'Genshin Impact' });
    const field = within(dialog).getByRole('textbox', { name: 'Original Resin current value' });
    act(() => field.focus());
    fireEvent.change(field, { target: { value: '42' } });
    expect(field).toHaveValue('42');

    fireEvent.keyDown(field, { key: 'Escape' });
    expect(close).not.toHaveBeenCalled();
    expect(commit).not.toHaveBeenCalled();
    expect(field).toHaveValue('100');
    expect(field).not.toHaveFocus();

    // Away from the field, Escape closes the drawer as before.
    fireEvent.keyDown(dialog, { key: 'Escape' });
    expect(close).toHaveBeenCalledOnce();
  });
});

describe('the G shortcut', () => {
  function Harness() {
    const [open, setOpen] = useState(false);
    useDrawerShortcut(() => setOpen(true));
    return (
      <>
        <input aria-label="Search" />
        <GameDrawer gameId="hsr" open={open} onClose={() => setOpen(false)} now={NOW} />
      </>
    );
  }

  it('opens the drawer, but never while typing or with a modifier', async () => {
    render(<Harness />);
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Search' }), { key: 'g' });
    fireEvent.keyDown(window, { key: 'g', ctrlKey: true });
    fireEvent.keyDown(window, { key: 'g', repeat: true });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    act(() => {
      fireEvent.keyDown(window, { key: 'g' });
    });
    expect(await screen.findByRole('dialog', { name: 'Star Rail' })).toBeInTheDocument();
  });

  it('stays quiet over an open dialog', async () => {
    const opened = vi.fn();
    function Quiet() {
      useDrawerShortcut(opened);
      return <div role="dialog" aria-label="Another sheet" />;
    }
    render(<Quiet />);
    fireEvent.keyDown(window, { key: 'G' });
    expect(opened).not.toHaveBeenCalled();
  });
});
