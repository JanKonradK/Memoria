import { render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { makeGame } from '../../shared/test/helpers';
import { GameLogo, logoKey, logoLines } from '../src/components/GameLogo';
import { logoRing } from '../src/game-logo-colors';
import { LOGO_ART } from '../src/game-logo-art';
import { LOGO_FRONTS } from '../src/game-logo-fronts';
import { GAME_PORTRAITS } from '../src/game-portraits';
import { useUI } from '../src/ui-store';

const genshin = makeGame({ id: 'eu', name: 'Genshin Impact', short: 'Genshin', presetKey: 'genshin' });
const custom = makeGame({ id: 'mine', name: 'My Custom Game', short: 'MCG', color: '#112233', color2: '#445566' });

describe('logoLines', () => {
  it('breaks after a colon, else after the first word', () => {
    expect(logoLines('Honkai: Star Rail')).toEqual(['Honkai:', 'Star Rail']);
    expect(logoLines('Genshin Impact')).toEqual(['Genshin', 'Impact']);
    expect(logoLines('Zenless Zone Zero')).toEqual(['Zenless', 'Zone Zero']);
    expect(logoLines('Neverness to Everness')).toEqual(['Neverness', 'To Everness']);
    expect(logoLines('  Wuthering Waves ')).toEqual(['Wuthering', 'Waves']);
  });

  it('keeps a single word, or a name that ends in a colon, on one line', () => {
    expect(logoLines('Nikke')).toEqual(['Nikke']);
    expect(logoLines('Honkai:')).toEqual(['Honkai:']);
  });
});

describe('logoRing', () => {
  it("uses a preset's logo colours", () => {
    expect(logoRing(genshin)).toEqual(['#e8c77a', '#2f4078']);
  });

  it("uses a custom game's own accents, with a pale partner when it has one colour", () => {
    expect(logoRing(custom)).toEqual(['#112233', '#445566']);
    expect(logoRing({ color: '#112233' })).toEqual(['#112233', '#f2f4f6']);
  });
});

describe('logoKey', () => {
  it('is the preset for a preset game, so every account of it shares one icon', () => {
    expect(logoKey(genshin)).toBe('genshin');
    expect(logoKey(makeGame({ id: 'asia', name: 'Genshin Impact', presetKey: 'genshin' }))).toBe('genshin');
  });

  it("is a custom game's own id", () => {
    expect(logoKey(custom)).toBe('mine');
  });
});

describe('GameLogo', () => {
  it('draws the ring in the two colours at the asked size', () => {
    const { container } = render(<GameLogo game={genshin} size={64} />);
    const logo = container.querySelector<HTMLElement>('[data-game-logo]')!;
    expect(logo).toHaveStyle({ width: '64px', height: '64px' });
    const fills = [...container.querySelectorAll('.game-logo-ring path')].map((path) => path.getAttribute('fill'));
    expect(fills).toEqual(['#e8c77a', '#2f4078']);
  });

  it("carries a preset's outlined full name once the full names load", async () => {
    const { container } = render(<GameLogo game={genshin} />);
    await waitFor(() =>
      expect(container.querySelector('.game-logo-face path')).toHaveAttribute('d', LOGO_FRONTS.genshin!),
    );
  });

  it('shows the short name, zoomed to fill it, on a small coin', () => {
    const { container } = render(<GameLogo game={genshin} size={36} />);
    expect(container.querySelector('.game-logo-face path')).toHaveAttribute('d', LOGO_ART.genshin!.back);
    expect(container.querySelector('.game-logo-face svg')).toHaveAttribute('viewBox', LOGO_ART.genshin!.backBox);
  });

  it('sets a custom game in text: two lines on a large coin, its short name on a small one', () => {
    const lines = (container: HTMLElement) =>
      [...container.querySelectorAll('.game-logo-line')].map((line) => line.getAttribute('data-line'));
    expect(lines(render(<GameLogo game={custom} />).container)).toEqual(['My', 'Custom Game']);
    expect(lines(render(<GameLogo game={custom} size={36} />).container)).toEqual(['MCG']);
  });

  it('is decorative, with one face and nothing to press', () => {
    const { container } = render(<GameLogo game={genshin} />);
    expect(container.querySelector('[data-game-logo]')).toHaveAttribute('aria-hidden');
    expect(container.querySelectorAll('.game-logo-face')).toHaveLength(1);
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('ships at least five curated character portraits per built-in game and honours shape, pulse, and character choice', () => {
    expect(Object.keys(GAME_PORTRAITS)).toHaveLength(10);
    for (const list of Object.values(GAME_PORTRAITS)) expect(list.length).toBeGreaterThanOrEqual(5);

    const { container, rerender } = render(<GameLogo game={genshin} />);
    expect(container.querySelector('[data-game-logo]')).toHaveAttribute('data-shape', 'squircle');
    expect(container.querySelector('[data-game-logo]')).toHaveAttribute('data-pulse');
    expect(container.querySelector('img.game-logo-portrait')).toHaveAttribute(
      'src',
      '/game-portraits/genshin-eula.webp',
    );

    useUI.getState().setGameIcon('genshin', { portrait: 'yae' });
    useUI.getState().setLogoShape('circle');
    useUI.getState().setLogoPulse(false);
    rerender(<GameLogo game={genshin} />);
    expect(container.querySelector('[data-game-logo]')).toHaveAttribute('data-shape', 'circle');
    expect(container.querySelector('[data-game-logo]')).not.toHaveAttribute('data-pulse');
    expect(container.querySelector('img.game-logo-portrait')).toHaveAttribute(
      'src',
      '/game-portraits/genshin-yae.webp',
    );
    useUI.getState().setGameIcon('genshin', null);
    useUI.getState().setLogoShape('squircle');
    useUI.getState().setLogoPulse(true);
  });
});
