import { useId, type CSSProperties } from 'react';
import {
  ACCENT_INK_STOPS,
  ACCENT_STOPS,
  findMarkColour,
  type MarkBackingId,
  type MarkColourId,
  type MarkShadingId,
  type MarkStops,
} from '../brand';
import { useUI } from '../ui-store';
import {
  MARK_BODY_PATH,
  MARK_CREASE_PATH,
  MARK_CROSS_SHADOW_PATH,
  MARK_FACETS,
  MARK_HEIGHT,
  MARK_PATH,
  MARK_RAMP,
  MARK_SHEEN_PATH,
  MARK_UNDER_PATH,
  MARK_VALLEY,
  MARK_WIDTH,
} from './mark-path';

const RAMP_OFFSETS = [0, 0.42, 0.78, 1] as const;
/** A square tile with the sculpted mark centered optically at ~58% height. */
const TILE = 56;
const ON_TILE = 1.24;
const TILE_INSET = {
  x: Number(((TILE - MARK_WIDTH * ON_TILE) / 2).toFixed(2)),
  y: Number(((TILE - MARK_HEIGHT * ON_TILE) / 2).toFixed(2)),
};
/** Continuous Apple-style squircle. */
const SQUIRCLE =
  'M20.5 0.5H35.5C55.5 0.5 55.5 0.5 55.5 20.5V35.5C55.5 55.5 55.5 55.5 35.5 55.5H20.5C0.5 55.5 0.5 55.5 0.5 35.5V20.5C0.5 0.5 0.5 0.5 20.5 0.5Z';

type LitShading = Exclude<MarkShadingId, 'flat'>;

/** Per-facet lift (+) or shade (-) across the four sculpted planes. */
const FACET_TONE: Record<LitShading, readonly [number, number, number, number]> = {
  luminous: [0.12, 0.04, -0.14, -0.22],
  sculpted: [0.16, 0.05, -0.26, -0.38],
  chiseled: [0.22, 0.08, -0.24, -0.34],
  celestial: [0.14, 0.06, -0.12, -0.18],
};

const FOLD_ALPHA: Record<LitShading, number> = {
  luminous: 0.55,
  sculpted: 0.82,
  chiseled: 0.65,
  celestial: 0.36,
};

const CREASE_ALPHA: Record<LitShading, number> = {
  luminous: 0.32,
  sculpted: 0.48,
  chiseled: 0.85,
  celestial: 0.68,
};

const SHEEN_ALPHA: Record<LitShading, number> = {
  luminous: 0.44,
  sculpted: 0.5,
  chiseled: 0.68,
  celestial: 0.45,
};

const paint = (colour: string): CSSProperties => ({ fill: colour });

export interface LogoProps {
  wordmark?: string;
  className?: string;
  /** Each defaults to the player's choice in Settings → Appearance. */
  colour?: MarkColourId;
  shading?: MarkShadingId;
  backing?: MarkBackingId;
  /** A live preview: lets the Celestial creases shimmer. */
  interactive?: boolean;
}

/**
 * The Memoria mark: a sculpted continuous silk ribbon arching into an M.
 * Generated from the same geometry as the app icons and intro splash
 * (app/scripts/mobius.mjs), so every surface agrees.
 */
export function Logo({ wordmark, className = '', colour, shading, backing, interactive = false }: LogoProps) {
  const chosenColour = useUI((s) => s.markColour);
  const chosenShading = useUI((s) => s.markShading);
  const chosenBacking = useUI((s) => s.markBacking);
  const theme = useUI((s) => s.theme);
  const uid = `mark-${useId().replace(/[^\w-]/g, '')}`;
  const metal = findMarkColour(colour ?? chosenColour);
  const lighting = shading ?? chosenShading;
  const tile = backing ?? chosenBacking;

  const onLight = theme === 'light' && (tile === 'bare' || tile === 'tinted');
  const preset = onLight ? metal.inkStops : metal.stops;
  const stops: MarkStops = preset === 'accent' ? (onLight ? ACCENT_INK_STOPS : ACCENT_STOPS) : preset;
  const shade = metal.shadowTint;
  const glint = onLight ? 0.45 : 1;
  const ramp = `url(#${uid}-ramp)`;

  const body =
    lighting === 'flat' ? (
      <path d={MARK_PATH} style={paint(stops[2])} />
    ) : (
      <>
        {lighting === 'celestial' && (
          <ellipse
            cx={MARK_VALLEY.x}
            cy={(MARK_VALLEY.notch + MARK_VALLEY.tip) / 2}
            rx={16}
            ry={12}
            fill={`url(#${uid}-bloom)`}
          />
        )}
        <path d={MARK_BODY_PATH} fill={ramp} />
        <g clipPath={`url(#${uid}-body)`}>
          {MARK_FACETS.map((facet) => {
            const v = FACET_TONE[lighting][facet.tone - 1]!;
            return (
              <path
                key={facet.tone}
                d={facet.d}
                style={paint(v > 0 ? '#ffffff' : shade)}
                fillOpacity={v > 0 ? v * glint : -v}
              />
            );
          })}
          <path
            d={MARK_CROSS_SHADOW_PATH}
            clipPath={`url(#${uid}-under)`}
            fill={`url(#${uid}-fold)`}
            opacity={FOLD_ALPHA[lighting]}
          />
          {lighting === 'sculpted' && (
            <rect width={MARK_WIDTH} height={9} fill={`url(#${uid}-sheen)`} opacity={0.45 * glint} />
          )}
          <path
            d={MARK_CREASE_PATH}
            fill="none"
            stroke="#ffffff"
            strokeWidth={lighting === 'chiseled' ? 0.34 : 0.24}
            strokeLinecap="round"
            strokeOpacity={CREASE_ALPHA[lighting] * glint}
            className={lighting === 'celestial' ? 'brand-mark-dust' : undefined}
          />
          <path d={MARK_SHEEN_PATH} fill="#ffffff" fillOpacity={SHEEN_ALPHA[lighting] * glint} />
          {lighting === 'chiseled' && (
            <path
              d={MARK_BODY_PATH}
              fill="none"
              stroke={`url(#${uid}-edge)`}
              strokeWidth={0.55}
              opacity={0.8 * glint}
            />
          )}
          {lighting === 'celestial' && (
            <ellipse
              cx={MARK_VALLEY.x}
              cy={5}
              rx={16}
              ry={8}
              fill={`url(#${uid}-core)`}
              opacity={onLight ? 0.25 : 0.75}
            />
          )}
        </g>
      </>
    );

  const backed = tile !== 'bare';
  return (
    <span className={`inline-flex items-center gap-2 ${className}`}>
      <svg
        aria-hidden="true"
        className="brand-mark h-6 w-auto shrink-0 overflow-visible"
        data-backing={tile}
        data-shading={lighting}
        data-colour={metal.id}
        data-interactive={interactive || undefined}
        viewBox={backed ? `0 0 ${TILE} ${TILE}` : `0 0 ${MARK_WIDTH} ${MARK_HEIGHT}`}
        fill="none"
      >
        <defs>
          <linearGradient
            id={`${uid}-ramp`}
            gradientUnits="userSpaceOnUse"
            x1={MARK_RAMP.x1}
            y1={MARK_RAMP.y1}
            x2={MARK_RAMP.x2}
            y2={MARK_RAMP.y2}
          >
            {stops.map((stop, index) => (
              <stop key={index} offset={RAMP_OFFSETS[index]} style={{ stopColor: stop }} />
            ))}
          </linearGradient>
          {lighting !== 'flat' && (
            <>
              <linearGradient
                id={`${uid}-fold`}
                gradientUnits="userSpaceOnUse"
                x1={MARK_VALLEY.x}
                y1="0"
                x2={MARK_VALLEY.x + 2.2}
                y2="0"
              >
                <stop offset="0" style={{ stopColor: shade, stopOpacity: 0.68 }} />
                <stop offset="1" style={{ stopColor: shade, stopOpacity: 0 }} />
              </linearGradient>
              <clipPath id={`${uid}-under`}>
                <path d={MARK_UNDER_PATH} />
              </clipPath>
              <clipPath id={`${uid}-body`}>
                <path d={MARK_BODY_PATH} />
              </clipPath>
            </>
          )}
          {lighting === 'sculpted' && (
            <linearGradient id={`${uid}-sheen`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="#ffffff" stopOpacity="0.82" />
              <stop offset="1" stopColor="#ffffff" stopOpacity="0" />
            </linearGradient>
          )}
          {lighting === 'chiseled' && (
            <linearGradient id={`${uid}-edge`} gradientUnits="userSpaceOnUse" x1="0" y1="0" x2="0" y2={MARK_HEIGHT}>
              <stop offset="0" stopColor="#ffffff" stopOpacity="0.95" />
              <stop offset="0.6" style={{ stopColor: metal.rimTint, stopOpacity: 0.5 }} />
              <stop offset="1" style={{ stopColor: metal.rimTint, stopOpacity: 0.15 }} />
            </linearGradient>
          )}
          {lighting === 'celestial' && (
            <>
              <radialGradient id={`${uid}-bloom`}>
                <stop offset="0" style={{ stopColor: metal.rimTint, stopOpacity: onLight ? 0.2 : 0.4 }} />
                <stop offset="1" style={{ stopColor: metal.rimTint, stopOpacity: 0 }} />
              </radialGradient>
              <radialGradient id={`${uid}-core`}>
                <stop offset="0" stopColor="#ffffff" stopOpacity="0.58" />
                <stop offset="1" stopColor="#ffffff" stopOpacity="0" />
              </radialGradient>
            </>
          )}
          {tile === 'obsidian' && (
            <>
              <linearGradient id={`${uid}-obsidian`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stopColor="#23283b" />
                <stop offset="1" stopColor="#0f111a" />
              </linearGradient>
              <linearGradient id={`${uid}-bezel`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stopColor="#ffffff" stopOpacity="0.22" />
                <stop offset="0.5" stopColor="#ffffff" stopOpacity="0.06" />
                <stop offset="1" stopColor="#ffffff" stopOpacity="0.1" />
              </linearGradient>
            </>
          )}
          {tile === 'gilded' && (
            <>
              <linearGradient id={`${uid}-obsidian`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stopColor="#1b1c24" />
                <stop offset="1" stopColor="#0d0e13" />
              </linearGradient>
              <linearGradient id={`${uid}-rim`} x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stopColor="#d9bd85" stopOpacity="0.72" />
                <stop offset="1" stopColor="#d9bd85" stopOpacity="0.24" />
              </linearGradient>
            </>
          )}
          {tile === 'tinted' && (
            <linearGradient id={`${uid}-glass`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" style={{ stopColor: 'var(--color-surface-2)' }} />
              <stop offset="1" style={{ stopColor: 'var(--color-surface-1)' }} />
            </linearGradient>
          )}
        </defs>
        {backed && (
          <path
            className="brand-mark-tile"
            d={SQUIRCLE}
            fill={tile === 'tinted' ? `url(#${uid}-glass)` : `url(#${uid}-obsidian)`}
            style={{
              stroke:
                tile === 'gilded'
                  ? `url(#${uid}-rim)`
                  : tile === 'tinted'
                    ? 'var(--color-line-edge)'
                    : `url(#${uid}-bezel)`,
            }}
            strokeWidth={tile === 'gilded' ? 0.9 : 1}
          />
        )}
        <g transform={backed ? `translate(${TILE_INSET.x} ${TILE_INSET.y}) scale(${ON_TILE})` : undefined}>{body}</g>
      </svg>
      {wordmark ? (
        <span className="font-semibold tracking-tight text-fg">{wordmark}</span>
      ) : (
        <span className="sr-only">Memoria</span>
      )}
    </span>
  );
}
