import { describe, expect, it } from 'vitest';
import { RING_PATH_LENGTH, ringPath, stadiumPath, sweepDasharray } from '../src/components/ring-geometry';
import {
  MARK_BODY_PATH,
  MARK_CREASE_PATH,
  MARK_CROSS_SHADOW_PATH,
  MARK_FACETS,
  MARK_HEIGHT,
  MARK_OVER_PATH,
  MARK_PATH,
  MARK_UNDER_PATH,
  MARK_WIDTH,
} from '../src/components/mark-path';
import { bandBounds, MARK, markParts, outlinePolygon } from '../scripts/mobius.mjs';
import { luminance } from '../src/util';

describe('stadiumPath', () => {
  it('is a pure circle when width equals height', () => {
    const circle = ringPath(40);
    expect(circle).toBe(stadiumPath(40, 40));
    // A circle has no straight run: both arc endpoints share the same x.
    expect(circle).toContain('M20 0');
    expect(circle).toContain('L20 0');
  });

  it('stretches only the flat edges, keeping the caps circular', () => {
    const height = 24;
    const wide = stadiumPath(90, height);
    // Caps stay at radius height/2 regardless of how far the middle stretches.
    expect(wide).toContain(`A12 12 0 0 1`);
    expect(wide).toContain('M12 0');
    expect(wide).toContain('L78 0');
  });

  it('never lets the width collapse below the cap diameter', () => {
    // A "width" narrower than the height would invert the straight run and
    // produce a self-crossing outline.
    const squashed = stadiumPath(4, 40);
    expect(squashed).toBe(stadiumPath(40, 40));
    expect(squashed).not.toMatch(/NaN|Infinity|-\d/);
  });

  it('returns empty for degenerate sizes rather than NaN geometry', () => {
    expect(stadiumPath(0, 10)).toBe('');
    expect(stadiumPath(10, 0)).toBe('');
    expect(stadiumPath(Number.NaN, 10)).toBe('');
  });
});

describe('sweepDasharray', () => {
  it('maps a 0..1 sweep onto the normalised path length', () => {
    expect(sweepDasharray(0)).toBe(`0 ${RING_PATH_LENGTH}`);
    expect(sweepDasharray(0.5)).toBe(`50 ${RING_PATH_LENGTH}`);
    expect(sweepDasharray(1)).toBe(`${RING_PATH_LENGTH} ${RING_PATH_LENGTH}`);
  });

  it('clamps out-of-range and non-finite input', () => {
    expect(sweepDasharray(-3)).toBe(`0 ${RING_PATH_LENGTH}`);
    expect(sweepDasharray(9)).toBe(`${RING_PATH_LENGTH} ${RING_PATH_LENGTH}`);
    expect(sweepDasharray(Number.NaN)).toBe(`0 ${RING_PATH_LENGTH}`);
  });

  it('leaves a visible gap for any sweep below 1', () => {
    // The gap IS the design language, so a partial sweep must never render closed.
    const [drawn] = sweepDasharray(0.999).split(' ');
    expect(Number(drawn)).toBeLessThan(RING_PATH_LENGTH);
  });
});

describe('the sculpted M mark', () => {
  type Point = { x: number; y: number };
  const parts = markParts();
  const { body, overStrand, underStrand, crossShadow, facets, creases } = parts;
  const drawn = (points: Point[]): Point[] => outlinePolygon(points, 14);
  const bodyPolygon = drawn(body.points);

  const area = (polygon: Point[]) =>
    Math.abs(
      polygon.reduce((sum, p, i) => {
        const q = polygon[(i + 1) % polygon.length];
        return sum + p.x * q.y - q.x * p.y;
      }, 0),
    ) / 2;
  const cross = (o: Point, a: Point, b: Point) => (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
  const segmentsCross = (a: Point, b: Point, c: Point, d: Point) =>
    cross(a, b, c) * cross(a, b, d) < 0 && cross(c, d, a) * cross(c, d, b) < 0;
  const isSimple = (polygon: Point[]) => {
    const n = polygon.length;
    for (let i = 0; i < n; i++) {
      for (let j = i + 2; j < n; j++) {
        if (i === 0 && j === n - 1) continue;
        if (segmentsCross(polygon[i], polygon[(i + 1) % n], polygon[j], polygon[(j + 1) % n])) return false;
      }
    }
    return true;
  };

  it('has balanced near-square proportions and mirror symmetry', () => {
    const bounds = bandBounds();
    expect(bounds.width / bounds.height).toBeGreaterThan(1.15);
    expect(bounds.width / bounds.height).toBeLessThan(1.45);
    expect(MARK_WIDTH / MARK_HEIGHT).toBeGreaterThan(1.15);
    expect(MARK_WIDTH / MARK_HEIGHT).toBeLessThan(1.45);
    expect(body.bounds.minX).toBeCloseTo(-body.bounds.maxX, 5);
  });

  it('stands as a sculpted M with two crowns, a deep valley notch, and four balanced facets', () => {
    expect(MARK.valley.notch.y).toBeLessThan(MARK.peaks[0].y - 0.5);
    expect(facets).toHaveLength(4);
    expect(new Set(facets.map((f) => f.tone))).toEqual(new Set([1, 2, 3, 4]));
    expect(facets.filter((f) => f.side === -1)).toHaveLength(2);
    expect(facets.filter((f) => f.side === 1)).toHaveLength(2);
    // The four sharp facets completely cover the filleted body silhouette.
    const facetArea = facets.reduce((sum, f) => sum + area(drawn(f.points)), 0);
    expect(facetArea / area(bodyPolygon)).toBeGreaterThan(0.99);
    expect(facetArea / area(bodyPolygon)).toBeLessThan(1.18);
    expect(creases).toHaveLength(3);
  });

  it('draws every outline without self-intersections', () => {
    expect(isSimple(bodyPolygon)).toBe(true);
    expect(isSimple(drawn(overStrand.points))).toBe(true);
    expect(isSimple(drawn(underStrand.points))).toBe(true);
    expect(isSimple(drawn(crossShadow.points))).toBe(true);
    for (const facet of facets) expect(isSimple(drawn(facet.points))).toBe(true);
  });

  it('exports every layer fitted to one box', () => {
    const layers = [
      MARK_BODY_PATH,
      MARK_OVER_PATH,
      MARK_UNDER_PATH,
      MARK_CROSS_SHADOW_PATH,
      ...MARK_FACETS.map((f) => f.d),
    ];
    for (const d of layers) {
      expect(d).toMatch(/^M[^M]+Z$/);
      expect(d).not.toMatch(/NaN|Infinity/);
    }
    expect(MARK_FACETS).toHaveLength(facets.length);
    expect(MARK_FACETS.map((f) => [f.tone, f.side])).toEqual(facets.map((f) => [f.tone, f.side]));
    expect(MARK_PATH).toBe(MARK_BODY_PATH);
    expect(MARK_CREASE_PATH.match(/M/g)).toHaveLength(3);
  });

  it('generates one closed silhouette path that stays inside its box', () => {
    expect(MARK_PATH.startsWith('M')).toBe(true);
    expect(MARK_PATH.endsWith('Z')).toBe(true);
    expect(MARK_PATH.match(/M/g)).toHaveLength(1);
    expect(MARK_PATH.match(/Z/g)).toHaveLength(1);
    const numbers = MARK_PATH.match(/-?\d+(\.\d+)?/g)!.map(Number);
    const xs = numbers.filter((_, i) => i % 2 === 0);
    const ys = numbers.filter((_, i) => i % 2 === 1);
    expect(Math.min(...xs)).toBeGreaterThanOrEqual(0);
    expect(Math.max(...xs)).toBeLessThanOrEqual(MARK_WIDTH);
    expect(Math.min(...ys)).toBeGreaterThanOrEqual(-0.6);
    expect(Math.max(...ys)).toBeLessThanOrEqual(MARK_HEIGHT + 0.6);
  });
});

describe('luminance', () => {
  it('uses normalized WCAG channel weights', () => {
    expect(luminance('#ffffff')).toBeCloseTo(1);
    expect(luminance('#000000')).toBe(0);
  });

  it('returns null for values it cannot parse', () => {
    expect(luminance('not-a-color')).toBeNull();
  });
});
