/**
 * Colour palettes for Settings -> Appearance. Each family defines dark flavour(s),
 * one light variant, and named accents; Light/Dark still follows Theme.
 * Memoria's own surfaces live in index.css (so picking Memoria only re-points
 * the accent); every other palette emits AA-verified hex tokens onto `:root`.
 */

import { contrast, legible, mix } from './game-color';

export type Theme = 'dark' | 'light';
type HueKey = 'green' | 'orange' | 'red' | 'pink' | 'yellow' | 'blue' | 'violet' | 'teal';

interface Variant {
  ground: string;
  panel?: string;
  raised: string;
  inset?: string;
  fg: string;
  soft?: string;
  muted: string;
  faint: string;
  hues: Record<HueKey, string>;
  accents: Record<string, string>;
}

export interface Flavour {
  id: string;
  name: string;
  dark: Variant;
}

export interface Family {
  id: string;
  name: string;
  flavours: Flavour[];
  lightName: string;
  light: Variant;
  /** In display order; `mono` (the text colour) is appended to every family. */
  accents: { id: string; name: string }[];
  defaultAccent: string;
}

export const MONO = 'mono';
export const DEFAULT_PALETTE = 'memoria';

const hex = (token: string) => (token === '-' ? undefined : `#${token}`);
const hexList = (row: string) => row.split(' ').map((token) => `#${token}`);

function parseAccents(spec: string): { id: string; name: string }[] {
  return spec.split('|').map((entry) => {
    const [id, name] = entry.split(':');
    return { id: id!, name: name! };
  });
}

function parseVariant(
  surfacesRow: string,
  inksRow: string,
  accentDefs: readonly { id: string }[],
  accentHexRow: string,
  hueMap: Record<HueKey, string> | string,
): Variant {
  const [ground, panel, raised, inset] = surfacesRow.split(' ').map(hex);
  const [fg, soft, muted, faint] = inksRow.split(' ').map(hex);
  const accentValues = hexList(accentHexRow);
  const accents = Object.fromEntries(accentDefs.map(({ id }, index) => [id, accentValues[index]!]));
  const hues =
    typeof hueMap === 'string'
      ? (() => {
          const [green, orange, red, pink, yellow, blue, violet, teal] = hexList(hueMap);
          return {
            green: green!,
            orange: orange!,
            red: red!,
            pink: pink!,
            yellow: yellow!,
            blue: blue!,
            violet: violet!,
            teal: teal!,
          };
        })()
      : (Object.fromEntries(
          (Object.entries(hueMap) as [HueKey, string][]).map(([key, ref]) => [key, accents[ref]!]),
        ) as Record<HueKey, string>);
  return { ground: ground!, panel, raised: raised!, inset, fg: fg!, soft, muted: muted!, faint: faint!, hues, accents };
}

function buildFamily({
  id,
  name,
  lightName,
  defaultAccent,
  accentSpec,
  hueMap,
  flavours,
  light,
}: {
  id: string;
  name: string;
  lightName: string;
  defaultAccent: string;
  accentSpec: string;
  hueMap: Record<HueKey, string> | { dark: string; light: string };
  flavours: readonly { id: string; name: string; surfaces: string; inks: string; accents: string }[];
  light: { surfaces: string; inks: string; accents: string };
}): Family {
  const accents = parseAccents(accentSpec);
  const darkHues =
    'dark' in hueMap ? (hueMap as { dark: string; light: string }).dark : (hueMap as Record<HueKey, string>);
  const lightHues =
    'light' in hueMap ? (hueMap as { dark: string; light: string }).light : (hueMap as Record<HueKey, string>);
  return {
    id,
    name,
    flavours: flavours.map((f) => ({
      id: f.id,
      name: f.name,
      dark: parseVariant(f.surfaces, f.inks, accents, f.accents, darkHues),
    })),
    lightName,
    light: parseVariant(light.surfaces, light.inks, accents, light.accents, lightHues),
    accents,
    defaultAccent,
  };
}

const TOKYO_NIGHT_INKS = 'c0caf5 a9b1d6 737aa2 565f89';
const TOKYO_DARK_ACCENTS = '7aa2f7 7dcfff bb9af7 9d7cd8 f7768e ff9e64 e0af68 9ece6a 73daca';

export const FAMILIES: Family[] = [
  buildFamily({
    id: 'memoria',
    name: 'Memoria',
    lightName: 'Porcelain',
    defaultAccent: 'blue',
    accentSpec: 'blue:Apple Blue|violet:Iris|green:Mint|amber:Champagne|rose:Coral',
    hueMap: {
      dark: '46d69c f2b65c ff6b78 ff8ab6 e0c07a 7eaaff c9a0ff 5ccfe6',
      light: '16784b 935700 c0283b b02a62 86651c 2a5bc4 7440b8 0b6b82',
    },
    flavours: [
      {
        id: 'memoria',
        name: 'Obsidian',
        surfaces: '121317 1a1b20 23242a 0d0e11',
        inks: 'f3f3f6 d9dae1 c5c7d1 4a4c58',
        accents: '5aaeff b7a2ff 46d69c e0c07a ff8ab6',
      },
    ],
    light: {
      surfaces: 'f7f7fa ffffff eef0f5 eceef3',
      inks: '1d1d22 34353d 43444c b9bbc6',
      accents: '0a5bd3 6a45c9 16784b 86651c b02a62',
    },
  }),
  buildFamily({
    id: 'catppuccin',
    name: 'Catppuccin',
    lightName: 'Latte',
    defaultAccent: 'mauve',
    accentSpec:
      'rosewater:Rosewater|flamingo:Flamingo|pink:Pink|mauve:Mauve|red:Red|maroon:Maroon|peach:Peach|yellow:Yellow|green:Green|teal:Teal|sky:Sky|sapphire:Sapphire|blue:Blue|lavender:Lavender',
    hueMap: {
      green: 'green',
      orange: 'peach',
      red: 'red',
      pink: 'pink',
      yellow: 'yellow',
      blue: 'blue',
      violet: 'mauve',
      teal: 'teal',
    },
    flavours: [
      {
        id: 'catppuccin-mocha',
        name: 'Mocha',
        surfaces: '1e1e2e - 313244 181825',
        inks: 'cdd6f4 bac2de a6adc8 6c7086',
        accents: 'f5e0dc f2cdcd f5c2e7 cba6f7 f38ba8 eba0ac fab387 f9e2af a6e3a1 94e2d5 89dceb 74c7ec 89b4fa b4befe',
      },
      {
        id: 'catppuccin-macchiato',
        name: 'Macchiato',
        surfaces: '24273a - 363a4f 1e2030',
        inks: 'cad3f5 b8c0e0 a5adcb 6e738d',
        accents: 'f4dbd6 f0c6c6 f5bde6 c6a0f6 ed8796 ee99a0 f5a97f eed49f a6da95 8bd5ca 91d7e3 7dc4e4 8aadf4 b7bdf8',
      },
      {
        id: 'catppuccin-frappe',
        name: 'Frappé',
        surfaces: '303446 - 414559 292c3c',
        inks: 'c6d0f5 b5bfe2 a5adce 737994',
        accents: 'f2d5cf eebebe f4b8e4 ca9ee6 e78284 ea999c ef9f76 e5c890 a6d189 81c8be 99d1db 85c1dc 8caaee babbf1',
      },
    ],
    light: {
      surfaces: 'eff1f5 f7f8fa e6e9ef e6e9ef',
      inks: '4c4f69 5c5f77 6c6f85 9ca0b0',
      accents: 'dc8a78 dd7878 ea76cb 8839ef d20f39 e64553 fe640b df8e1d 40a02b 179299 04a5e5 209fb5 1e66f5 7287fd',
    },
  }),
  buildFamily({
    id: 'kanagawa',
    name: 'Kanagawa',
    lightName: 'Lotus',
    defaultAccent: 'blue',
    accentSpec:
      'blue:Crystal blue|violet:Oni violet|pink:Sakura pink|red:Wave red|orange:Surimi orange|yellow:Carp yellow|green:Spring green|aqua:Wave aqua',
    hueMap: {
      green: 'green',
      orange: 'orange',
      red: 'red',
      pink: 'pink',
      yellow: 'yellow',
      blue: 'blue',
      violet: 'violet',
      teal: 'aqua',
    },
    flavours: [
      {
        id: 'kanagawa-wave',
        name: 'Wave',
        surfaces: '1f1f28 - 2a2a37 16161d',
        inks: 'dcd7ba c8c093 9a988c 54546d',
        accents: '7e9cd8 957fb8 d27e99 e46876 ffa066 e6c384 98bb6c 7aa89f',
      },
      {
        id: 'kanagawa-dragon',
        name: 'Dragon',
        surfaces: '181616 - 282727 12120f',
        inks: 'c5c9c5 a6a69c 9e9b93 625e5a',
        accents: '8ba4b0 8992a7 a292a3 c4746e b6927b c4b28a 87a987 8ea4a2',
      },
    ],
    light: {
      surfaces: 'f2ecbc f6f1cc e5ddb0 e7dba0',
      inks: '545464 43436c 716e61 8a8980',
      accents: '4d699b 624c83 b35b79 c84053 cc6d00 77713f 6f894e 597b75',
    },
  }),
  buildFamily({
    id: 'rose-pine',
    name: 'Rosé Pine',
    lightName: 'Dawn',
    defaultAccent: 'iris',
    accentSpec: 'iris:Iris|foam:Foam|pine:Pine|rose:Rose|love:Love|gold:Gold',
    hueMap: {
      green: 'foam',
      orange: 'gold',
      red: 'love',
      pink: 'rose',
      yellow: 'gold',
      blue: 'pine',
      violet: 'iris',
      teal: 'foam',
    },
    flavours: [
      {
        id: 'rose-pine',
        name: 'Main',
        surfaces: '191724 1f1d2e 26233a -',
        inks: 'e0def4 - 908caa 6e6a86',
        accents: 'c4a7e7 9ccfd8 31748f ebbcba eb6f92 f6c177',
      },
      {
        id: 'rose-pine-moon',
        name: 'Moon',
        surfaces: '232136 2a273f 393552 -',
        inks: 'e0def4 - 908caa 6e6a86',
        accents: 'c4a7e7 9ccfd8 3e8fb0 ea9a97 eb6f92 f6c177',
      },
    ],
    light: {
      surfaces: 'faf4ed fffaf3 f2e9e1 f2e9e1',
      inks: '575279 - 797593 9893a5',
      accents: '907aa9 56949f 286983 d7827e b4637a ea9d34',
    },
  }),
  buildFamily({
    id: 'gruvbox',
    name: 'Gruvbox',
    lightName: 'Light',
    defaultAccent: 'yellow',
    accentSpec: 'yellow:Yellow|orange:Orange|red:Red|purple:Purple|blue:Blue|aqua:Aqua|green:Green',
    hueMap: {
      green: 'green',
      orange: 'orange',
      red: 'red',
      pink: 'purple',
      yellow: 'yellow',
      blue: 'blue',
      violet: 'purple',
      teal: 'aqua',
    },
    flavours: [
      {
        id: 'gruvbox',
        name: 'Medium',
        surfaces: '282828 32302f 3c3836 1d2021',
        inks: 'ebdbb2 d5c4a1 a89984 665c54',
        accents: 'fabd2f fe8019 fb4934 d3869b 83a598 8ec07c b8bb26',
      },
    ],
    light: {
      surfaces: 'fbf1c7 f9f5d7 ebdbb2 f2e5bc',
      inks: '3c3836 504945 7c6f64 bdae93',
      accents: 'b57614 af3a03 9d0006 8f3f71 076678 427b58 79740e',
    },
  }),
  buildFamily({
    id: 'tokyo-night',
    name: 'Tokyo Night',
    lightName: 'Day',
    defaultAccent: 'blue',
    accentSpec:
      'blue:Blue|cyan:Cyan|magenta:Magenta|purple:Purple|red:Red|orange:Orange|yellow:Yellow|green:Green|teal:Teal',
    hueMap: {
      green: 'green',
      orange: 'orange',
      red: 'red',
      pink: 'magenta',
      yellow: 'yellow',
      blue: 'blue',
      violet: 'purple',
      teal: 'teal',
    },
    flavours: [
      {
        id: 'tokyo-night',
        name: 'Night',
        surfaces: '1a1b26 - 292e42 16161e',
        inks: TOKYO_NIGHT_INKS,
        accents: TOKYO_DARK_ACCENTS,
      },
      {
        id: 'tokyo-night-storm',
        name: 'Storm',
        surfaces: '24283b - 2f344d 1f2335',
        inks: TOKYO_NIGHT_INKS,
        accents: TOKYO_DARK_ACCENTS,
      },
    ],
    light: {
      surfaces: 'e1e2e7 e9e9ed d0d5e3 d0d5e3',
      inks: '3760bf 4a5a9a 6172b0 a8aecb',
      accents: '2e7de9 007197 9854f1 7847bd f52a65 b15c00 8c6c3e 587539 118c74',
    },
  }),
];

/** The family and flavour a stored palette id names; Memoria for anything unknown. */
export function findPalette(id: string | null | undefined): { family: Family; flavour: Flavour } {
  for (const family of FAMILIES) {
    const flavour = family.flavours.find((candidate) => candidate.id === id);
    if (flavour) return { family, flavour };
  }
  return { family: FAMILIES[0]!, flavour: FAMILIES[0]!.flavours[0]! };
}

export function isPaletteId(id: unknown): id is string {
  return typeof id === 'string' && FAMILIES.some((family) => family.flavours.some((flavour) => flavour.id === id));
}

/** The accents offered for a family, with Mono (the text colour) last. */
export function accentChoices(family: Family): { id: string; name: string }[] {
  return [...family.accents, { id: MONO, name: 'Mono' }];
}

export function resolveAccent(family: Family, accent: string | null | undefined): string {
  return accentChoices(family).some((choice) => choice.id === accent) ? accent! : family.defaultAccent;
}

function variantOf(palette: string, theme: Theme): Variant {
  const { family, flavour } = findPalette(palette);
  return theme === 'dark' ? flavour.dark : family.light;
}

export interface Surfaces {
  ground: string;
  panel: string;
  raised: string;
  inset: string;
}

/** The hexes game colours are judged against. */
export function surfacesOf(palette: string, theme: Theme): Surfaces {
  const variant = variantOf(palette, theme);
  const toward = theme === 'dark' ? '#000000' : '#ffffff';
  return {
    ground: variant.ground,
    panel: variant.panel ?? mix(variant.raised, variant.ground, 0.4),
    raised: variant.raised,
    inset: variant.inset ?? mix(variant.ground, toward, 0.8),
  };
}

function ink(color: string, grounds: string[], minimum = 4.5): string {
  let result = color;
  for (let pass = 0; pass < 3; pass += 1) for (const ground of grounds) result = legible(result, ground, minimum);
  return result;
}

/** The accent's raw colour, for a swatch. Mono is the text colour. */
export function accentSwatch(palette: string, theme: Theme, accent: string): string {
  const variant = variantOf(palette, theme);
  return accent === MONO ? variant.fg : (variant.accents[accent] ?? variant.fg);
}

function accentVars(palette: string, theme: Theme, accent: string): Record<string, string> {
  const { family } = findPalette(palette);
  const surfaces = surfacesOf(palette, theme);
  const swatch = accentSwatch(palette, theme, resolveAccent(family, accent));
  const mark = ink(swatch, [surfaces.ground, surfaces.panel, surfaces.raised], 4.5);
  return {
    '--color-accent': mark,
    '--color-accent-2': mark,
    '--color-accent-fg': mark,
    '--color-on-accent': contrast(mark, '#0a0a0b') >= contrast(mark, '#f4f4f6') ? '#0a0a0b' : '#f4f4f6',
    '--nav-ink': mark,
    '--focus-ring-color': mark,
  };
}

/** Custom properties for `:root` for a palette, theme and accent; Memoria sets only the accent. */
export function paletteVars(palette: string, theme: Theme, accent: string | null | undefined): Record<string, string> {
  const { family, flavour } = findPalette(palette);
  const resolved = resolveAccent(family, accent);
  if (family.id === 'memoria') return accentVars(flavour.id, theme, resolved);

  const variant = variantOf(flavour.id, theme);
  const { ground, panel, raised, inset } = surfacesOf(flavour.id, theme);
  const grounds = [ground, panel, raised, inset];
  const dark = theme === 'dark';
  const text = (color: string) => ink(color, grounds);
  const line = (share: number) => mix(variant.fg, ground, share);
  const { hues } = variant;
  const red = text(hues.red);
  const orange = text(hues.orange);
  const dangerBg = mix(hues.red, ground, dark ? 0.14 : 0.1);
  const warnBg = mix(hues.orange, ground, dark ? 0.14 : 0.1);
  const muted = text(variant.muted);
  const soft = text(variant.soft ?? mix(variant.fg, variant.muted, 0.6));
  const fg = text(variant.fg);
  const gold = text(hues.yellow);

  return {
    '--color-surface-0': ground,
    '--color-surface-1': panel,
    '--color-surface-2': raised,
    '--color-inset': inset,
    '--color-popover': dark ? raised : panel,
    '--panel-hi': panel,
    '--panel-lo': panel,
    '--color-fg': fg,
    '--color-fg-soft': soft,
    '--color-muted': muted,
    '--color-dim': muted,
    '--color-faint': variant.faint,
    '--color-fg-invert': ground,
    '--color-ok': text(hues.green),
    '--color-ok-fg': text(hues.green),
    '--color-warn': orange,
    '--color-warn-fg': ink(orange, [...grounds, warnBg]),
    '--color-danger': red,
    '--color-danger-fg': ink(red, [...grounds, dangerBg]),
    '--color-later': muted,
    '--color-danger-bg': dangerBg,
    '--color-warn-bg': warnBg,
    '--color-gold': gold,
    '--color-gold-hi': mix(gold, fg, 0.65),
    '--color-gold-lo': mix(gold, ground, 0.7),
    '--color-cyan': text(hues.teal),
    '--color-rose': text(hues.pink),
    '--color-tag-event': text(hues.blue),
    '--color-tag-banner': text(hues.violet),
    '--color-tag-cycle': text(hues.green),
    '--color-tag-patch': muted,
    '--color-tag-maintenance': red,
    '--color-tag-daily': orange,
    '--color-tag-weekly': text(hues.teal),
    '--color-line-hairline': line(dark ? 0.07 : 0.08),
    '--color-line': line(dark ? 0.1 : 0.12),
    '--color-line-edge': line(dark ? 0.14 : 0.17),
    '--color-line-strong': line(dark ? 0.19 : 0.25),
    '--glass-bg': `color-mix(in oklch, ${raised} 82%, transparent)`,
    ...accentVars(flavour.id, theme, resolved),
  };
}

/** Every property `paletteVars` can set, so switching palettes clears the last one. */
export const PALETTE_PROPERTIES = Object.keys(paletteVars('catppuccin-mocha', 'dark', null));
