/**
 * Curated fan-favorite character icons per built-in game, stored as
 * crisp 512x512 WebP files under /game-portraits/<presetKey>-<id>.webp.
 */
export interface CharacterPortrait {
  readonly id: string;
  readonly name: string;
}

export const GAME_PORTRAITS: Readonly<Record<string, readonly CharacterPortrait[]>> = {
  genshin: [
    { id: 'eula', name: 'Eula' },
    { id: 'yae', name: 'Yae Miko' },
    { id: 'mavuika', name: 'Mavuika' },
    { id: 'nefer', name: 'Nefer' },
    { id: 'mavuika-sun', name: 'Mavuika · Sun' },
  ],
  hsr: [
    { id: 'firefly', name: 'Firefly' },
    { id: 'castorice', name: 'Castorice' },
    { id: 'robin', name: 'Robin' },
    { id: 'aglaea', name: 'Aglaea' },
    { id: 'acheron', name: 'Acheron' },
    { id: 'stelle', name: 'Stelle' },
  ],
  zzz: [
    { id: 'miyabi', name: 'Miyabi' },
    { id: 'yixuan', name: 'Yixuan' },
    { id: 'yixuan-gold', name: 'Yixuan · Gold' },
    { id: 'anby', name: 'Anby' },
    { id: 'masked', name: 'Scarlet Veil' },
  ],
  wuwa: [
    { id: 'aemeath', name: 'Aemeath' },
    { id: 'yangyang', name: 'Yangyang' },
    { id: 'sakura', name: 'Sakura' },
    { id: 'changli', name: 'Changli' },
    { id: 'shorekeeper', name: 'Shorekeeper' },
  ],
  nte: [
    { id: 'mint', name: 'Mint' },
    { id: 'blackbird', name: 'Blackbird' },
    { id: 'blackbird-rose', name: 'Blackbird · Rose' },
    { id: 'rock-lead', name: 'NTE · Guitar' },
    { id: 'rock-pink', name: 'NTE · Neon' },
  ],
  nikke: [
    { id: 'endless-blush', name: 'Endless' },
    { id: 'endless-smile', name: 'Endless · Halo' },
    { id: 'endless-gold', name: 'Endless · Gold' },
    { id: 'dorothy', name: 'Dorothy' },
    { id: 'eternity', name: 'Eternity' },
  ],
  endfield: [
    { id: 'perlica', name: 'Perlica' },
    { id: 'laevatain', name: 'Laevatain' },
    { id: 'yvonne', name: 'Yvonne' },
    { id: 'chen', name: 'Chen Qianyu' },
    { id: 'ember', name: 'Ember' },
  ],
  uma: [
    { id: 'spe', name: 'Special Week' },
    { id: 'goldship', name: 'Gold Ship' },
    { id: 'riceshower', name: 'Rice Shower' },
    { id: 'teio', name: 'Tokai Teio' },
    { id: 'mcqueen', name: 'Mejiro McQueen' },
  ],
  lads: [
    { id: 'sylus', name: 'Sylus' },
    { id: 'rafayel', name: 'Rafayel' },
    { id: 'zayne', name: 'Zayne' },
    { id: 'xavier', name: 'Xavier' },
    { id: 'caleb', name: 'Caleb' },
  ],
  crumble: [
    { id: 'shadowmilk', name: 'Shadow Milk' },
    { id: 'blackpearl', name: 'Black Pearl' },
    { id: 'eternalsugar', name: 'Eternal Sugar' },
    { id: 'darkcacao', name: 'Dark Cacao' },
    { id: 'gingerbrave', name: 'GingerBrave' },
  ],
};

/** The curated character portraits for a built-in preset game, or empty for custom games. */
export function portraitsForGame(presetKey?: string): readonly CharacterPortrait[] {
  return presetKey ? (GAME_PORTRAITS[presetKey] ?? []) : [];
}

/** True when `value` names one of the curated portraits for `presetKey`. */
export function isPortraitId(presetKey: string, value: unknown): value is string {
  return typeof value === 'string' && portraitsForGame(presetKey).some((entry) => entry.id === value);
}

/** Resolves the public WebP URL for a game's chosen (or default #1) character portrait. */
export function portraitUrl(presetKey?: string, chosenId?: string): string | null {
  const list = portraitsForGame(presetKey);
  if (list.length === 0 || !presetKey) return null;
  const pick = (chosenId && list.find((entry) => entry.id === chosenId)) || list[0]!;
  return `/game-portraits/${presetKey}-${pick.id}.webp`;
}
