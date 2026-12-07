// The Memoria mark: a continuous sculpted silk ribbon arching into an M.
//
// Two smooth rounded crowns rise from machined pill feet and sweep into a
// cradled valley resting on the baseline. Three subtle structural folds divide
// the ribbon into four softly lit facets so the mark reads like brushed Apple
// hardware at 16px, 24px, 64px, and 512px.
//
// Zero dependencies and no DOM: the same geometry feeds the SVG mark (favicon,
// in-app logo, splash mask) and the pixel renderer behind the PNG/ICO icons.

/** The sculpted ribbon, in the 100-wide design grid. */
export const SHAPE = {
  /** Constant ribbon thickness on both pillars and diagonals. */
  ribbon: 18.5,
  /** Balanced diagonal pitch (1.18 ≈ 49.7°). */
  slope: 1.18,
  /** Soft, Apple-continuous fillet radii across crowns, feet, valley, and inner folds. */
  foot: 5.2,
  peak: 6.8,
  tip: 7.5,
  notch: 3.0,
  innerFold: 1.8,
};

const T = SHAPE.ribbon;
const K = T * Math.hypot(1, SHAPE.slope); // vertical depth of a diagonal band
const NOTCH = 50 * SHAPE.slope; // where upper diagonal edges meet
/** Full baseline height on the 100-wide grid. */
export const DESIGN_HEIGHT = NOTCH + K;
const INNER = SHAPE.slope * T + K; // inner fold junction down each pillar

// Exact vertex overshoot so the circular valley-tip fillet lands flush on the baseline.
const VALLEY_HALF_ANGLE = Math.atan(1 / SHAPE.slope);
const VALLEY_OVERSHOOT = SHAPE.tip * (1 / Math.sin(VALLEY_HALF_ANGLE) - 1);

/** Design grid (y down) → math space (y up, centred, x in [-1, 1]). */
const D = (X, Y, r = 0) => ({ x: (X - 50) / 50, y: (DESIGN_HEIGHT / 2 - Y) / 50, sharp: true, r: r / 50 });
const mirrorPoint = (p) => ({ ...p, x: -p.x });
const mirror = (points) => points.map(mirrorPoint);
const reversed = (points) => [...points].reverse();

const H = DESIGN_HEIGHT;
const PEAK = D(0, 0, SHAPE.peak);
const FOLD = D(T, INNER, SHAPE.innerFold);
const NOTCH_PT = D(50, NOTCH, SHAPE.notch);
const TIP = D(50, H + VALLEY_OVERSHOOT, SHAPE.tip);
const FOOT_OUT = D(0, H, SHAPE.foot);
const FOOT_IN = D(T, H, SHAPE.foot);

/** Both ribbons as one smooth sculpted outline, clockwise from the left foot. */
function buildBody() {
  return [
    FOOT_OUT,
    PEAK,
    NOTCH_PT,
    mirrorPoint(PEAK),
    mirrorPoint(FOOT_OUT),
    mirrorPoint(FOOT_IN),
    mirrorPoint(FOLD),
    TIP,
    FOLD,
    FOOT_IN,
  ];
}

/** Sharp copies, for facets and strands clipped cleanly inside the filleted body. */
const sharp = (points) => points.map((p) => ({ ...p, r: 0 }));

/** Left half of the ribbon (pillar + diagonal), sweeping OVER at the center valley. */
function buildOverStrand() {
  return sharp([FOOT_OUT, PEAK, NOTCH_PT, TIP, FOLD, FOOT_IN]);
}

/**
 * The four sculptural facets, ordered by light response:
 * 1 = left pillar (brightest crown catchlight), 2 = right diagonal (secondary crest),
 * 3 = left diagonal (soft mid-tone sweep), 4 = right pillar (deepest grounding plane).
 */
const CROWN_APEX_X = SHAPE.peak;
const CROWN_SPLIT = D(CROWN_APEX_X, 0);

function buildFacets() {
  const pillar = sharp([FOOT_OUT, D(0, 0), CROWN_SPLIT, FOLD, FOOT_IN]);
  const diagonal = sharp([CROWN_SPLIT, NOTCH_PT, TIP, FOLD]);
  return [
    { tone: 1, side: -1, points: pillar },
    { tone: 3, side: -1, points: diagonal },
    { tone: 2, side: 1, points: reversed(mirror(diagonal)) },
    { tone: 4, side: 1, points: reversed(mirror(pillar)) },
  ];
}

/** Soft fold shadow cast where the left ribbon sweeps over the right ribbon at the valley. */
function buildCrossShadow() {
  const mid = NOTCH + 0.48 * (H - NOTCH);
  return [NOTCH_PT, D(58, mid), D(50, H + VALLEY_OVERSHOOT), D(42, mid)].map((p) => ({ ...p, r: 0 }));
}

/** Tapered specular highlight sliver along an edge. */
function sliver(a, b, normal, inset, width, n = 10) {
  const outer = [];
  const inner = [];
  for (let i = 0; i <= n; i++) {
    const f = i / n;
    const X = a[0] + (b[0] - a[0]) * f;
    const Y = a[1] + (b[1] - a[1]) * f;
    const w = width * Math.sin(Math.PI * f) ** 0.75;
    outer.push(D(X + normal[0] * inset, Y + normal[1] * inset));
    if (i > 0 && i < n) inner.push(D(X + normal[0] * (inset + w), Y + normal[1] * (inset + w)));
  }
  return [...outer, ...reversed(inner)].map((p) => ({ ...p, r: 0 }));
}

/** Two silky catchlights where top-left ambient light kisses the ribbon. */
function buildSheens() {
  const along = [-50, NOTCH];
  const len = Math.hypot(...along);
  const dir = [along[0] / len, along[1] / len];
  const into = [-dir[1], dir[0]];
  const fix = into[1] < 0 ? [-into[0], -into[1]] : into;
  return [
    sliver([0, 18], [0, 62], [1, 0], 1.8, 2.8),
    sliver([100 + dir[0] * 18, dir[1] * 18], [100 + dir[0] * 48, dir[1] * 48], fix, 1.5, 2.2),
  ];
}

// Compute actual fillet tangency starts for the creases so hairlines stay neatly inside the rounded body.
const PEAK_TOP_Y = 12.4;
const CREASES = [
  [D(CROWN_APEX_X + 0.5, PEAK_TOP_Y + 0.8), D(T, INNER)],
  [D(50, NOTCH + 3.2), D(50, H - 0.5)],
  [D(100 - CROWN_APEX_X - 0.5, PEAK_TOP_Y + 0.8), D(100 - T, INNER)],
].map((line) => line.map((p) => ({ x: p.x, y: p.y })));

const OVER = buildOverStrand();

/** Everything about the mark's proportions, in math space (y up). */
export const MARK = {
  peaks: [PEAK, mirrorPoint(PEAK)].map(({ x, y }) => ({ x, y })),
  valley: { notch: { x: 0, y: NOTCH_PT.y }, tip: { x: 0, y: TIP.y } },
  folds: [FOLD, mirrorPoint(FOLD)].map(({ x, y }) => ({ x, y })),
  ribbon: T / 50,
  body: buildBody(),
  overStrand: OVER,
  underStrand: reversed(mirror(OVER)),
  crossShadow: buildCrossShadow(),
  sheens: buildSheens(),
  facets: buildFacets(),
  creases: CREASES,
};

// --- outlines --------------------------------------------------------------

function segmentControls(p0, p1, p2, p3) {
  const c1 = p1.sharp
    ? { x: p1.x + (p2.x - p1.x) / 3, y: p1.y + (p2.y - p1.y) / 3 }
    : { x: p1.x + (p2.x - p0.x) / 6, y: p1.y + (p2.y - p0.y) / 6 };
  const c2 = p2.sharp
    ? { x: p2.x - (p2.x - p1.x) / 3, y: p2.y - (p2.y - p1.y) / 3 }
    : { x: p2.x - (p3.x - p1.x) / 6, y: p2.y - (p3.y - p1.y) / 6 };
  return [p1, c1, c2, p2];
}

/**
 * A closed outline as segments. A vertex with fillet radius `r` becomes an exact
 * circular cubic-Bézier arc tangent to both adjacent edges.
 */
function segments(points) {
  const n = points.length;
  const filleted = points.some((p) => p.r > 0);
  if (!filleted) {
    return points.map((_, i) => {
      const [a, b, c, d] = segmentControls(
        points[(i - 1 + n) % n],
        points[i],
        points[(i + 1) % n],
        points[(i + 2) % n],
      );
      return a.sharp && d.sharp ? { line: true, from: a, to: d } : { from: a, c1: b, c2: c, to: d };
    });
  }
  const corners = points.map((v, i) => {
    if (!(v.r > 0)) return { in: v, out: v };
    const p = points[(i - 1 + n) % n];
    const q = points[(i + 1) % n];
    const al = Math.hypot(p.x - v.x, p.y - v.y);
    const bl = Math.hypot(q.x - v.x, q.y - v.y);
    const ua = { x: (p.x - v.x) / al, y: (p.y - v.y) / al };
    const ub = { x: (q.x - v.x) / bl, y: (q.y - v.y) / bl };
    const half = Math.acos(Math.max(-1, Math.min(1, ua.x * ub.x + ua.y * ub.y))) / 2;
    const d = Math.min(v.r / Math.tan(half), al * 0.48, bl * 0.48);
    const rEff = d * Math.tan(half);
    const h = (4 / 3) * Math.tan((Math.PI - 2 * half) / 4) * rEff;
    const a = { x: v.x + ua.x * d, y: v.y + ua.y * d };
    const b = { x: v.x + ub.x * d, y: v.y + ub.y * d };
    return {
      in: a,
      out: b,
      arc: {
        from: a,
        c1: { x: a.x - ua.x * h, y: a.y - ua.y * h },
        c2: { x: b.x - ub.x * h, y: b.y - ub.y * h },
        to: b,
      },
    };
  });
  const out = [];
  for (let i = 0; i < n; i++) {
    const c = corners[i];
    if (c.arc) out.push(c.arc);
    out.push({ line: true, from: c.out, to: corners[(i + 1) % n].in });
  }
  return out;
}

const cubicAt = (s, u) => {
  const w = 1 - u;
  return {
    x: w * w * w * s.from.x + 3 * w * w * u * s.c1.x + 3 * w * u * u * s.c2.x + u * u * u * s.to.x,
    y: w * w * w * s.from.y + 3 * w * w * u * s.c1.y + 3 * w * u * u * s.c2.y + u * u * u * s.to.y,
  };
};

export function outlinePolygon(points, perSegment = 14) {
  const out = [];
  for (const s of segments(points)) {
    if (s.line) out.push({ x: s.from.x, y: s.from.y });
    else for (let k = 0; k < perSegment; k++) out.push(cubicAt(s, k / perSegment));
  }
  return out;
}

function closedSubpath(points, f) {
  const segs = segments(points);
  let d = `M${f(segs[0].from.x)} ${f(segs[0].from.y)}`;
  segs.forEach((s, i) => {
    if (s.line) {
      if (i < segs.length - 1) d += `L${f(s.to.x)} ${f(s.to.y)}`;
    } else d += `C${f(s.c1.x)} ${f(s.c1.y)} ${f(s.c2.x)} ${f(s.c2.y)} ${f(s.to.x)} ${f(s.to.y)}`;
  });
  return `${d}Z`;
}

export function outlinePath(points, precision = 2) {
  const f = (v) => Number(v.toFixed(precision));
  return closedSubpath(points, f);
}

function boundsOf(polygon) {
  const box = {
    minX: Math.min(...polygon.map((p) => p.x)),
    minY: Math.min(...polygon.map((p) => p.y)),
    maxX: Math.max(...polygon.map((p) => p.x)),
    maxY: Math.max(...polygon.map((p) => p.y)),
  };
  return { ...box, width: box.maxX - box.minX, height: box.maxY - box.minY };
}
const withBounds = (points) => ({ points, bounds: boundsOf(outlinePolygon(points)) });

export function markParts(mark = MARK) {
  return {
    body: withBounds(mark.body),
    overStrand: withBounds(mark.overStrand),
    underStrand: withBounds(mark.underStrand),
    crossShadow: withBounds(mark.crossShadow),
    sheens: mark.sheens.map(withBounds),
    facets: mark.facets.map((facet) => ({ ...facet, ...withBounds(facet.points) })),
    creases: mark.creases,
  };
}

export function bandBounds(mark = MARK) {
  return markParts(mark).body.bounds;
}

export function markAspect(mark = MARK) {
  const b = bandBounds(mark);
  return b.width / b.height;
}

export function fitMark({ width, height, padding = 0, mark = MARK }) {
  const bounds = bandBounds(mark);
  const scale = Math.min((width - padding * 2) / bounds.width, (height - padding * 2) / bounds.height);
  const cx = width / 2 - ((bounds.minX + bounds.maxX) / 2) * scale;
  const cy = height / 2 + ((bounds.minY + bounds.maxY) / 2) * scale;
  return {
    scale,
    point: (p) => ({ x: cx + p.x * scale, y: cy - p.y * scale }),
    place: (points) => points.map((p) => ({ ...p, x: cx + p.x * scale, y: cy - p.y * scale, r: (p.r ?? 0) * scale })),
  };
}

export function markLayers({ width, height, padding = 0, mark = MARK, precision = 2 } = {}) {
  const parts = markParts(mark);
  const { place, point } = fitMark({ width, height, padding, mark });
  const f = (v) => Number(v.toFixed(precision));
  const d = (points) => closedSubpath(place(points), f);
  const creases = parts.creases
    .map(([a, b]) => {
      const pa = point(a);
      const pb = point(b);
      return `M${f(pa.x)} ${f(pa.y)}L${f(pb.x)} ${f(pb.y)}`;
    })
    .join('');
  return {
    body: d(parts.body.points),
    overStrand: d(parts.overStrand.points),
    underStrand: d(parts.underStrand.points),
    crossShadow: d(parts.crossShadow.points),
    sheens: parts.sheens.map((s) => d(s.points)),
    facets: parts.facets.map((facet) => ({ d: d(facet.points), tone: facet.tone, side: facet.side })),
    creases,
    notch: point(mark.valley.notch),
    valley: point(mark.valley.tip),
  };
}

export function markPath(options) {
  return markLayers(options).body;
}
