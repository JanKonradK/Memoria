/** Thin-stroke caption glyphs, drawn on a 12px grid so a 1.4px line lands crisp. */
const GLYPH = {
  width: 12,
  height: 12,
  viewBox: '0 0 12 12',
  fill: 'none',
  stroke: 'currentColor',
  strokeWidth: 1.4,
  strokeLinecap: 'round',
  strokeLinejoin: 'round',
  'aria-hidden': true,
  focusable: false,
} as const;

export type CaptionGlyphKind = 'minimize' | 'maximize' | 'restore' | 'close' | 'pin' | 'pinned';

/** The window chrome's and the quick card's caption-button glyphs. */
export function CaptionGlyph({ kind }: { kind: CaptionGlyphKind }) {
  return (
    <svg {...GLYPH}>
      {kind === 'minimize' && <path d="M2.5 6h7" />}
      {kind === 'maximize' && <rect x="2.5" y="2.5" width="7" height="7" rx="1.75" />}
      {kind === 'restore' && (
        <>
          <rect x="2.25" y="4" width="5.75" height="5.75" rx="1.5" />
          <path d="M4.25 2.25h3.75a1.75 1.75 0 0 1 1.75 1.75v3.75" />
        </>
      )}
      {kind === 'close' && <path d="m3 3 6 6m0-6-6 6" />}
      {(kind === 'pin' || kind === 'pinned') && (
        <>
          <path d="M7.5 2.5 9.5 4.5 7 7l.5 2.5L3 5l2.5.5z" fill={kind === 'pinned' ? 'currentColor' : undefined} />
          <path d="m4.75 7.25-2.25 2.25" />
        </>
      )}
    </svg>
  );
}
