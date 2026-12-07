import { deflateSync } from 'node:zlib';
import { bandBounds, fitMark, MARK, markParts, outlinePolygon } from './mobius.mjs';

// --- minimal PNG encoder (RGBA, 8-bit) ---
const CRC_TABLE = new Int32Array(256).map((_, n) => {
  let c = n;
  for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
  return c;
});
function crc32(buf) {
  let c = -1;
  for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
  return (c ^ -1) >>> 0;
}
function chunk(type, data) {
  const t = Buffer.from(type, 'ascii');
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([t, data])));
  return Buffer.concat([len, t, data, crc]);
}

function filterScanlines(size, pixels) {
  const bpp = 4;
  const stride = size * bpp;
  const out = Buffer.alloc(size * (stride + 1));
  const prior = new Uint8Array(stride);
  const candidate = new Uint8Array(stride);
  const best = new Uint8Array(stride);

  for (let y = 0; y < size; y++) {
    const row = pixels.subarray(y * stride, (y + 1) * stride);
    let bestType = 0;
    let bestScore = Infinity;
    for (let type = 0; type <= 4; type++) {
      let score = 0;
      for (let i = 0; i < stride; i++) {
        const a = i >= bpp ? row[i - bpp] : 0;
        const b = prior[i];
        const c = i >= bpp ? prior[i - bpp] : 0;
        let value;
        if (type === 0) value = row[i];
        else if (type === 1) value = row[i] - a;
        else if (type === 2) value = row[i] - b;
        else if (type === 3) value = row[i] - ((a + b) >> 1);
        else {
          const p = a + b - c;
          const pa = Math.abs(p - a);
          const pb = Math.abs(p - b);
          const pc = Math.abs(p - c);
          value = row[i] - (pa <= pb && pa <= pc ? a : pb <= pc ? b : c);
        }
        const byte = value & 0xff;
        candidate[i] = byte;
        score += byte > 127 ? 256 - byte : byte;
      }
      if (score < bestScore) {
        bestScore = score;
        bestType = type;
        best.set(candidate);
      }
    }
    out[y * (stride + 1)] = bestType;
    out.set(best, y * (stride + 1) + 1);
    prior.set(row);
  }
  return out;
}

export function encodePng(size, pixels) {
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(size, 0);
  ihdr.writeUInt32BE(size, 4);
  ihdr[8] = 8;
  ihdr[9] = 6;
  const raw = filterScanlines(size, pixels);
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
    chunk('IHDR', ihdr),
    chunk('IDAT', deflateSync(raw, { level: 9 })),
    chunk('IEND', Buffer.alloc(0)),
  ]);
}

function fillPolygon(points, size, cover = new Float32Array(size * size), rows = 5) {
  if (points.length < 3) return cover;
  let top = Infinity;
  let bottom = -Infinity;
  for (const p of points) {
    top = Math.min(top, p.y);
    bottom = Math.max(bottom, p.y);
  }
  const weight = 1 / rows;
  const firstRow = Math.max(0, Math.floor(top * rows));
  const lastRow = Math.min(size * rows - 1, Math.ceil(bottom * rows));
  const crossings = [];
  for (let sy = firstRow; sy <= lastRow; sy++) {
    const y = (sy + 0.5) / rows;
    const py = Math.floor(sy / rows);
    crossings.length = 0;
    for (let i = 0; i < points.length; i++) {
      const a = points[i];
      const b = points[(i + 1) % points.length];
      if ((a.y <= y && b.y > y) || (b.y <= y && a.y > y)) {
        crossings.push({ x: a.x + ((y - a.y) * (b.x - a.x)) / (b.y - a.y), direction: b.y > a.y ? 1 : -1 });
      }
    }
    if (crossings.length < 2) continue;
    crossings.sort((a, b) => a.x - b.x);
    let winding = 0;
    for (let i = 0; i < crossings.length - 1; i++) {
      winding += crossings[i].direction;
      if (!winding) continue;
      const xa = Math.max(0, crossings[i].x);
      const xb = Math.min(size, crossings[i + 1].x);
      if (xb <= xa) continue;
      const ia = Math.floor(xa);
      const ib = Math.min(size - 1, Math.floor(xb));
      const row = py * size;
      if (ia === ib) {
        cover[row + ia] += (xb - xa) * weight;
        continue;
      }
      cover[row + ia] += (ia + 1 - xa) * weight;
      for (let x = ia + 1; x < ib; x++) cover[row + x] += weight;
      if (ib < size) cover[row + ib] += (xb - ib) * weight;
    }
  }
  return cover;
}

function clampCover(cover) {
  for (let i = 0; i < cover.length; i++) if (cover[i] > 1) cover[i] = 1;
  return cover;
}

function blur(src, size, radius) {
  const r = Math.max(1, Math.round(radius));
  let a = Float32Array.from(src);
  let b = new Float32Array(src.length);
  for (let pass = 0; pass < 2; pass++) {
    for (let y = 0; y < size; y++) {
      let sum = 0;
      for (let x = -r; x <= r; x++) sum += a[y * size + Math.min(size - 1, Math.max(0, x))];
      for (let x = 0; x < size; x++) {
        b[y * size + x] = sum / (2 * r + 1);
        sum += a[y * size + Math.min(size - 1, x + r + 1)] - a[y * size + Math.max(0, x - r)];
      }
    }
    [a, b] = [b, a];
    for (let x = 0; x < size; x++) {
      let sum = 0;
      for (let y = -r; y <= r; y++) sum += a[Math.min(size - 1, Math.max(0, y)) * size + x];
      for (let y = 0; y < size; y++) {
        b[y * size + x] = sum / (2 * r + 1);
        sum += a[Math.min(size - 1, y + r + 1) * size + x] - a[Math.max(0, y - r) * size + x];
      }
    }
    [a, b] = [b, a];
  }
  return a;
}

// --- palette: Apple satin midnight-iris glass squircle + luminous pearl-silver ribbon ---
const FIELD_TOP = [0x23, 0x28, 0x3b];
const FIELD_BOT = [0x0f, 0x11, 0x1a];
const FIELD_GLOW = [0x58, 0x82, 0xe8];

const GLYPH_RAMP = [
  { at: 0, color: [0xff, 0xff, 0xff] },
  { at: 0.42, color: [0xf1, 0xf4, 0xfb] },
  { at: 0.78, color: [0xc8, 0xd1, 0xe4] },
  { at: 1, color: [0x90, 0x9c, 0xb5] },
];
const LIGHT = { x: 0.36, y: 0.64 };
const WHITE = [0xff, 0xff, 0xff];
const SHADE = [0x15, 0x1a, 0x2b];
const FACET_TONE = { 1: 0.12, 2: 0.04, 3: -0.14, 4: -0.22 };
const SMALL_TONE = { 1: 0.06, 2: 0, 3: -0.1, 4: -0.15 };
const RIM = [0xff, 0xff, 0xff];
const RIM_ALPHA = { top: 0.28, bottom: 0.07 };

const clamp01 = (v) => (v < 0 ? 0 : v > 1 ? 1 : v);
const mix = (a, b, t) => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t];
function ramp(g) {
  for (let i = 1; i < GLYPH_RAMP.length; i++) {
    const from = GLYPH_RAMP[i - 1];
    const to = GLYPH_RAMP[i];
    if (g <= to.at) return mix(from.color, to.color, (g - from.at) / (to.at - from.at));
  }
  return GLYPH_RAMP.at(-1).color;
}

function strokeSegment(a, b, width, size, cover) {
  const nx = -(b.y - a.y);
  const ny = b.x - a.x;
  const l = Math.hypot(nx, ny) || 1;
  const ox = (nx / l) * (width / 2);
  const oy = (ny / l) * (width / 2);
  return fillPolygon(
    [
      { x: a.x + ox, y: a.y + oy },
      { x: b.x + ox, y: b.y + oy },
      { x: b.x - ox, y: b.y - oy },
      { x: a.x - ox, y: a.y - oy },
    ],
    size,
    cover,
    8,
  );
}

function markLayout(size, fit) {
  const padding = (size * (1 - fit)) / 2;
  const { place, point, scale } = fitMark({ width: size, height: size, padding });
  const parts = markParts(MARK);
  const poly = (points) => outlinePolygon(place(points), 12);
  const bounds = bandBounds(MARK);
  const corner = point({ x: bounds.minX, y: bounds.maxY });
  return {
    scale,
    notch: point(MARK.valley.notch),
    box: { left: corner.x, top: corner.y, width: bounds.width * scale, height: bounds.height * scale },
    body: poly(parts.body.points),
    under: poly(parts.underStrand.points),
    shadow: poly(parts.crossShadow.points),
    sheens: parts.sheens.map((s) => poly(s.points)),
    facets: parts.facets.map((x) => ({ tone: x.tone, polygon: poly(x.points) })),
    creases: parts.creases.map(([a, b]) => [point(a), point(b)]),
  };
}

/** Draw the icon and return the raw RGBA pixel buffer for `size`×`size`. */
export function drawPixels(size, { maskable = false, squircle = true } = {}) {
  const px = new Uint8Array(size * size * 4);
  const small = size <= 32;
  const fit = maskable ? 0.56 : small ? 0.72 : size < 48 ? 0.68 : 0.62;
  const layout = markLayout(size, fit);
  const rows = size <= 64 ? 8 : 5;
  const body = clampCover(fillPolygon(layout.body, size, undefined, rows));
  const facets = layout.facets.map((x) => ({
    tone: x.tone,
    cover: clampCover(fillPolygon(x.polygon, size, undefined, rows)),
  }));
  let under, shadow, sheen, crease, dropShadow;
  if (!small) {
    under = clampCover(fillPolygon(layout.under, size, undefined, rows));
    shadow = blur(clampCover(fillPolygon(layout.shadow, size, undefined, rows)), size, layout.scale * 0.018);
    const sheenCover = new Float32Array(size * size);
    for (const polygon of layout.sheens) fillPolygon(polygon, size, sheenCover, rows);
    sheen = blur(clampCover(sheenCover), size, layout.scale * 0.014);
    const creaseCover = new Float32Array(size * size);
    const width = Math.max(0.75, layout.scale * 0.006);
    for (const [a, b] of layout.creases) strokeSegment(a, b, width, size, creaseCover);
    crease = clampCover(creaseCover);
    // Soft ambient shadow directly underneath the floating ribbon
    dropShadow = blur(body, size, Math.max(2, size * 0.032));
  }
  const { box, notch } = layout;
  const rimmed = !maskable && squircle && size >= 48;
  const rimWidth = Math.max(1.2, size / 260);
  const exponent = 4.6;
  const half = size / 2;
  const shellRadius = half - size * 0.012;
  const tones = small ? SMALL_TONE : FACET_TONE;
  const foldReach = layout.scale * 0.14;
  const shadowOffsetY = Math.max(1, Math.round(size * 0.022));

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const i = y * size + x;
      const o = i * 4;
      const u = (x + 0.5 - half) / shellRadius;
      const v = (y + 0.5 - half) / shellRadius;
      let shell = 1;
      let inset = Infinity;
      if (!maskable && squircle) {
        const fsq = Math.pow(Math.pow(Math.abs(u), exponent) + Math.pow(Math.abs(v), exponent), 1 / exponent);
        inset = (1 - fsq) * shellRadius;
        shell = clamp01(inset * 0.75 + 0.5);
        if (shell <= 0) continue;
      }

      // Apple satin obsidian-iris tile gradient + subtle top-left atmospheric sheen
      const vt = clamp01((v + 1) / 2);
      let color = mix(FIELD_TOP, FIELD_BOT, vt);
      const glowDist = Math.hypot((u + 0.25) * 0.9, (v + 0.65) * 1.15);
      const glowAlpha = Math.max(0, 1 - glowDist * 0.85) ** 2 * 0.22;
      if (glowAlpha > 0) color = mix(color, FIELD_GLOW, glowAlpha);

      // Soft cast shadow from the sculpted M onto the obsidian tile
      if (dropShadow && y >= shadowOffsetY) {
        const ds = dropShadow[(y - shadowOffsetY) * size + x];
        if (ds > 0.001) color = mix(color, [0x04, 0x05, 0x09], ds * 0.48);
      }

      if (rimmed) {
        const rimAlpha = RIM_ALPHA.top + (RIM_ALPHA.bottom - RIM_ALPHA.top) * vt;
        color = mix(color, RIM, rimAlpha * clamp01(rimWidth + 0.5 - inset));
      }

      let alpha = maskable || squircle ? shell : 0;
      const bc = body[i];
      if (bc > 0) {
        const gx = clamp01((x + 0.5 - box.left) / box.width);
        const gy = clamp01((y + 0.5 - box.top) / box.height);
        let fg = ramp(clamp01(gx * LIGHT.x + gy * LIGHT.y));
        for (const f of facets) {
          const fc = f.cover[i];
          if (fc <= 0) continue;
          const t = tones[f.tone];
          fg = mix(fg, t > 0 ? WHITE : SHADE, Math.abs(t) * fc);
        }
        if (!small) {
          const uc = under[i];
          if (uc > 0) {
            const sc = shadow[i];
            if (sc > 0) {
              const fall = clamp01(1 - Math.max(0, x + 0.5 - notch.x) / foldReach);
              fg = mix(fg, SHADE, 0.42 * sc * uc * (0.35 + 0.65 * fall));
            }
          }
          const cc = crease[i];
          if (cc > 0) fg = mix(fg, WHITE, 0.28 * cc);
          const sh = sheen[i];
          if (sh > 0) fg = mix(fg, WHITE, 0.44 * sh);
        }
        color = mix(color, fg, bc);
        alpha = maskable || squircle ? shell : Math.max(alpha, bc);
      }
      px[o] = Math.round(color[0]);
      px[o + 1] = Math.round(color[1]);
      px[o + 2] = Math.round(color[2]);
      px[o + 3] = Math.round(alpha * 255);
    }
  }
  return px;
}

export function drawPng(size, options) {
  return encodePng(size, drawPixels(size, options));
}
