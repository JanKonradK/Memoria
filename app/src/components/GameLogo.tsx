import { useEffect, useLayoutEffect, useRef, useState, useSyncExternalStore, type CSSProperties } from 'react';
import type { Game } from '@memoria/shared';
import { titleStyle, useTitleFont } from '../fonts';
import { contrast } from '../game-color';
import { LOGO_ART } from '../game-logo-art';
import { RING_A, RING_B } from '../game-logo-ring';
import { logoRing } from '../game-logo-colors';
import { useUI } from '../ui-store';
import { GAME_GLYPHS, type GlyphId, type LogoShape, type LogoStyle } from '../game-glyphs';
import { portraitUrl } from '../game-portraits';
import '../game-logo.css';

type LogoGame = Pick<Game, 'name' | 'short' | 'color' | 'color2' | 'color3' | 'titleFont'> &
  Partial<Pick<Game, 'id' | 'presetKey'>>;

/** The coin sits inside the orbital bezel: its disc in the artwork's 1024 box, and that disc as a share of the logo. */
const COIN_BOX = '116 116 792 792';
const COIN_SHARE = 880 / 1024;

/** Near-black or white, whichever reads better on a coin filled with `fill`. */
function inkOn(fill: string): string {
  return contrast(fill, '#0b0b0d') >= contrast(fill, '#ffffff') ? '#0b0b0d' : '#ffffff';
}

/**
 * The full names on large coins' fronts: a third of the logo artwork, kept off
 * the startup path because a list draws only small coins. Fetched the first
 * time a large preset coin is drawn; until then its front shows the short name.
 */
let fronts: Record<string, string> | null = null;
let frontsRequested = false;
const frontsListeners = new Set<() => void>();
function requestFronts() {
  if (frontsRequested) return;
  frontsRequested = true;
  void import('../game-logo-fronts')
    .then((module) => {
      fronts = module.LOGO_FRONTS;
      frontsListeners.forEach((listener) => listener());
    })
    .catch(() => {
      frontsRequested = false;
    });
}
function useLogoFronts(wanted: boolean): Record<string, string> | null {
  useEffect(() => {
    if (wanted) requestFronts();
  }, [wanted]);
  return useSyncExternalStore(
    (listener) => {
      frontsListeners.add(listener);
      return () => frontsListeners.delete(listener);
    },
    () => fronts,
  );
}

/**
 * Breaks a game name over the two lines of its logo: after the first colon when
 * there is one, otherwise after the first word.
 */
export function logoLines(name: string): [string] | [string, string] {
  const text = name.trim();
  const colon = text.indexOf(':');
  if (colon !== -1) {
    const head = text.slice(0, colon + 1);
    const rest = text.slice(colon + 1).trim();
    return rest === '' ? [head] : [head, rest];
  }
  const [first = '', ...others] = text.split(/\s+/);
  if (others.length === 0) return [first];
  const rest = others.join(' ');
  return [first, rest.charAt(0).toUpperCase() + rest.slice(1)];
}

/**
 * The key a game's icon choice is remembered against. Every account of one
 * preset game is the same logo, so they share it wherever that game is drawn.
 */
export function logoKey(game: Pick<LogoGame, 'presetKey' | 'id' | 'name'>): string {
  return game.presetKey ?? game.id ?? game.name;
}

/**
 * A name set in the game's face for a coin with no artwork (a custom game).
 * Faces differ too much in width to size a name by its letter count, so it is
 * set at the largest size that suits the coin and scaled down to the room inside.
 */
function FaceText({
  lines,
  font,
  room,
  size,
}: {
  lines: string[];
  font: string | undefined;
  room: number;
  size: number;
}) {
  const ref = useRef<HTMLSpanElement>(null);
  const [fit, setFit] = useState(1);
  const text = lines.join(' ');
  useTitleFont(font);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    let live = true;
    const measure = () => {
      if (live && node.offsetWidth > 0) setFit(Math.min(1, room / node.offsetWidth));
    };
    measure();
    // The first measure can land before the game's face has loaded, and faces
    // load on demand, so measure again whenever one lands.
    void document.fonts?.ready.then(measure);
    document.fonts?.addEventListener?.('loadingdone', measure);
    return () => {
      live = false;
      document.fonts?.removeEventListener?.('loadingdone', measure);
    };
  }, [room, text, font, size]);
  const style: CSSProperties = {
    ...titleStyle(font),
    paddingInline: 0,
    fontSize: size,
    lineHeight: 1.05,
    textAlign: 'center',
    whiteSpace: 'nowrap',
    transform: `scale(${fit})`,
  };
  return (
    <span ref={ref} className="game-logo-name" style={style}>
      {/* Drawn letters, not text: the name is already beside the coin, so it
          must not be read or matched a second time. */}
      {lines.map((line, index) => (
        <span key={index} className="game-logo-line block" data-line={line} />
      ))}
    </span>
  );
}

/**
 * The round game logo: a two-colour ring around a coin carrying the game's
 * full name, or its short name on a coin too small to read the full one.
 * Decorative: the game's name is always beside it.
 */
export function GameLogo({
  game,
  size = 56,
  className = '',
  variant,
  glyph: glyphOverride,
  portrait: portraitOverride,
  shape: shapeOverride,
  pulse: pulseOverride,
}: {
  game: LogoGame;
  /** Rendered diameter in CSS pixels. */
  size?: number;
  className?: string;
  /** Draws this style whatever the player chose (Settings' previews). */
  variant?: LogoStyle;
  glyph?: GlyphId;
  /** Draws this character portrait whatever the player chose (Settings' character picker). */
  portrait?: string;
  /** Draws this silhouette whatever the player chose (Settings' shape picker). */
  shape?: LogoShape;
  /** Overrides the pulsing border toggle (Settings' previews). */
  pulse?: boolean;
}) {
  const key = logoKey(game);
  const choice = useUI((ui) => ui.gameIcons[key]);
  const defaultStyle = useUI((ui) => ui.logoStyle);
  const defaultShape = useUI((ui) => ui.logoShape);
  const defaultPulse = useUI((ui) => ui.logoPulse);
  const logoStyle = variant ?? choice?.style ?? defaultStyle;
  const logoShape = shapeOverride ?? defaultShape;
  const logoPulse = pulseOverride ?? defaultPulse;

  const [ringA, ringB] = logoRing(game);
  const art = game.presetKey ? LOGO_ART[game.presetKey] : undefined;
  const portraitSrc = portraitUrl(game.presetKey, portraitOverride ?? choice?.portrait);
  const coin = size * COIN_SHARE;
  // A full name set small enough to fit a list-sized coin is unreadable, so a
  // small coin shows the short name (ZZZ, NTE, WuWa).
  const small = size < 44;
  const loadedFronts = useLogoFronts(Boolean(art) && !small);
  const body = (
    <>
      <svg viewBox="0 0 1024 1024" className="game-logo-ring">
        <circle className="game-logo-track" cx={512} cy={512} r={491} />
        <path d={RING_A} fill={ringA} style={{ stroke: ringA }} />
        <path d={RING_B} fill={ringB} style={{ stroke: ringB }} />
      </svg>
      <span className="game-logo-coin">
        <span className="game-logo-face">
          {art ? (
            <svg viewBox={small ? art.backBox : COIN_BOX} className="game-logo-art">
              <path d={small ? art.back : (loadedFronts?.[game.presetKey!] ?? art.back)} fill="currentColor" />
            </svg>
          ) : (
            <FaceText
              lines={small ? [game.short.trim() || game.name.trim() || '?'] : logoLines(game.name)}
              font={game.titleFont}
              room={coin * 0.82}
              size={coin * (small ? 0.4 : 0.24)}
            />
          )}
          {portraitSrc && <img src={portraitSrc} alt="" decoding="async" className="game-logo-portrait" />}
        </span>
      </span>
    </>
  );
  const style = {
    width: size,
    height: size,
    '--logo-size': `${size}px`,
    // For looks that paint the coin in the game's colours (Clean) or glow them.
    '--logo-a': ringA,
    '--logo-b': ringB,
    '--logo-on-a': inkOn(ringA),
    '--logo-on-b': inkOn(ringB),
  } as CSSProperties;

  if (logoStyle !== 'coin')
    return (
      <AltLogo
        game={game}
        size={size}
        className={className}
        logoStyle={logoStyle}
        shape={logoShape}
        pulse={logoPulse}
        glyph={glyphOverride ?? choice?.glyph ?? 'star'}
        art={art}
        vars={style}
      />
    );
  return (
    <span
      data-game-logo
      data-small={small || undefined}
      data-portrait={portraitSrc ? '' : undefined}
      data-shape={logoShape}
      data-pulse={logoPulse ? '' : undefined}
      className={`game-logo ${className}`}
      style={style}
      aria-hidden
    >
      {body}
    </span>
  );
}

/**
 * A game's icon in a style the player chose instead of the coin: a soft-cornered
 * badge with its short name, its initial on a disc, or a symbol on a disc, all
 * in the game's two colours. Decorative, like a plain coin.
 */
function AltLogo({
  game,
  size,
  className,
  logoStyle,
  shape,
  pulse,
  glyph,
  art,
  vars,
}: {
  game: LogoGame;
  size: number;
  className: string;
  logoStyle: Exclude<LogoStyle, 'coin'>;
  shape: LogoShape;
  pulse: boolean;
  glyph: GlyphId;
  art: { back: string; backBox: string } | undefined;
  vars: CSSProperties;
}) {
  const short = game.short.trim() || game.name.trim() || '?';
  const initial = (game.name.trim() || short).charAt(0).toUpperCase();
  useTitleFont(logoStyle === 'monogram' ? game.titleFont : undefined);
  return (
    <span
      data-game-logo
      data-logo-style={logoStyle}
      data-shape={shape}
      data-pulse={pulse ? '' : undefined}
      data-small={size < 44 || undefined}
      className={`game-logo game-logo-alt ${className}`}
      style={vars}
      aria-hidden
    >
      {logoStyle === 'symbol' ? (
        <svg viewBox="0 0 24 24" className="game-logo-glyph">
          <path d={GAME_GLYPHS[glyph].d} fill="currentColor" fillRule="evenodd" />
        </svg>
      ) : logoStyle === 'monogram' ? (
        <span className="game-logo-initial" style={{ ...titleStyle(game.titleFont), fontSize: size * 0.52 }}>
          {initial}
        </span>
      ) : art ? (
        <svg viewBox={art.backBox} className="game-logo-badge-art">
          <path d={art.back} fill="currentColor" />
        </svg>
      ) : (
        <FaceText lines={[short]} font={game.titleFont} room={size * 0.78} size={size * 0.36} />
      )}
    </span>
  );
}
