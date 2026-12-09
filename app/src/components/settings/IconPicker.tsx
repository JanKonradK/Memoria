import * as Popover from '@radix-ui/react-dropdown-menu';
import type { Game } from '@memoria/shared';
import { GAME_GLYPHS, GLYPH_IDS, LOGO_SHAPES, LOGO_STYLES, type GlyphId, type LogoStyle } from '../../game-glyphs';
import { portraitsForGame } from '../../game-portraits';
import { ICON_SETS, NavIcon, type NavGlyph } from '../../nav-icons';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { GameLogo, logoKey } from '../GameLogo';
import { useIdentityColors } from '../roster';
import { SwatchGrid } from '../primitives';
import { Select, Toggle, Tooltip } from '../ui';
import { SettingRow } from './SettingRow';
import './looks-settings.css';

const PREVIEW: NavGlyph[] = ['today', 'backlog', 'calendar', 'games', 'settings'];
const SAMPLE = { name: 'Sample Game', short: 'SG', color: '#e8c66a', color2: '#3d6bd8' };

/** The places' icon sets, each shown as its five icons; choosing one applies it everywhere. */
export function IconSetRow() {
  const iconSet = useUI((s) => s.iconSet);
  const setIconSet = useUI((s) => s.setIconSet);
  return (
    <SettingRow label="Icons" kind="choice" control="below">
      <SwatchGrid
        label="Icons"
        value={iconSet}
        onChange={setIconSet}
        options={ICON_SETS.map((set) => ({
          id: set.id,
          label: set.name,
          blurb: set.blurb,
          preview: (
            <span aria-hidden className="icon-set-preview">
              {PREVIEW.map((glyph, index) => (
                <span key={glyph} data-current={index === 0 || undefined}>
                  <NavIcon glyph={glyph} set={set.id} />
                </span>
              ))}
            </span>
          ),
        }))}
      />
    </SettingRow>
  );
}

/**
 * How game icons look: one style for every game, and any game's own choice
 * over it (its style, and its symbol when it wears one).
 */
export function GameIconsRow() {
  const logoStyle = useUI((s) => s.logoStyle);
  const setLogoStyle = useUI((s) => s.setLogoStyle);
  const logoShape = useUI((s) => s.logoShape);
  const setLogoShape = useUI((s) => s.setLogoShape);
  const logoPulse = useUI((s) => s.logoPulse);
  const setLogoPulse = useUI((s) => s.setLogoPulse);
  const gameIcons = useUI((s) => s.gameIcons);
  const setGameIcon = useUI((s) => s.setGameIcon);
  const all = useApp((s) => s.state.games);
  const identity = useIdentityColors(all);
  const games = all
    .filter((game) => !game.deleted)
    .sort((a, b) => a.sort - b.sort)
    .map((game) => ({ ...game, ...(identity[game.id] ?? {}) }));
  // Every account of one game shares its coin, so each game is listed once.
  const seen = new Set<string>();
  const distinct = games.filter((game) => {
    const key = logoKey(game);
    if (seen.has(key)) return false;
    seen.add(key);
    return true;
  });
  const sample = distinct[0] ?? SAMPLE;

  return (
    <>
      <SettingRow label="Game icons" kind="choice" control="below">
        <SwatchGrid
          label="Game icons"
          value={logoStyle}
          onChange={setLogoStyle}
          options={LOGO_STYLES.map((style) => ({
            id: style.id,
            label: style.name,
            blurb: style.blurb,
            preview: (
              <span aria-hidden className="logo-style-preview">
                <GameLogo game={sample} size={40} variant={style.id} glyph="star" />
                {distinct[1] && <GameLogo game={distinct[1]} size={40} variant={style.id} glyph="moon" />}
              </span>
            ),
          }))}
        />
      </SettingRow>
      <SettingRow label="Icon shape" kind="choice" control="below">
        <SwatchGrid
          label="Icon shape"
          value={logoShape}
          onChange={setLogoShape}
          options={LOGO_SHAPES.map((shape) => ({
            id: shape.id,
            label: shape.name,
            blurb: shape.blurb,
            preview: (
              <span aria-hidden className="logo-style-preview">
                <GameLogo game={sample} size={40} variant="coin" shape={shape.id} />
                {distinct[1] && <GameLogo game={distinct[1]} size={40} variant="coin" shape={shape.id} />}
              </span>
            ),
          }))}
        />
      </SettingRow>
      <SettingRow label="Pulsing game borders" hint="Breathe each game's signature colours around its icon.">
        <Toggle checked={logoPulse} onChange={setLogoPulse} label="Pulsing game borders" />
      </SettingRow>
      {distinct.length > 0 && (
        <SettingRow label="Each game" hint="Pick a character icon, style, or symbol for any game." control="below">
          <ul className="game-icon-list">
            {distinct.map((game) => {
              const key = logoKey(game);
              const choice = gameIcons[key] ?? {};
              const style = choice.style ?? logoStyle;
              const portraits = portraitsForGame(game.presetKey);
              const activePortrait = choice.portrait ?? portraits[0]?.id;
              const choose = (id: string) =>
                setGameIcon(key, { ...choice, portrait: id === portraits[0]?.id ? undefined : id });
              // One tab stop, on the chosen portrait; arrows move the choice like any radio group.
              const stop = Math.max(
                0,
                portraits.findIndex((entry) => entry.id === activePortrait),
              );
              return (
                <li key={key} className="game-icon-row">
                  <GameLogo game={game} size={40} />
                  <span className="game-icon-name">{game.name}</span>
                  <Select
                    aria-label={`${game.name} icon style`}
                    value={choice.style ?? 'default'}
                    onChange={(event) => {
                      const value = event.target.value;
                      setGameIcon(key, {
                        ...choice,
                        style: value === 'default' ? undefined : (value as LogoStyle),
                      });
                    }}
                  >
                    <option value="default">
                      Like the rest ({LOGO_STYLES.find((item) => item.id === logoStyle)!.name})
                    </option>
                    {LOGO_STYLES.map((item) => (
                      <option key={item.id} value={item.id}>
                        {item.name}
                      </option>
                    ))}
                  </Select>
                  {style === 'symbol' && (
                    <GlyphPicker
                      game={game}
                      value={choice.glyph ?? 'star'}
                      onChange={(glyph) => setGameIcon(key, { ...choice, glyph })}
                    />
                  )}
                  {style === 'coin' && portraits.length > 0 && (
                    <div
                      className="portrait-picker"
                      role="radiogroup"
                      aria-label={`${game.name} character icon`}
                      onKeyDown={(event) => {
                        const next = radioKeyTarget(event.key, stop, portraits.length);
                        if (next < 0) return;
                        event.preventDefault();
                        choose(portraits[next]!.id);
                        event.currentTarget.querySelectorAll<HTMLElement>('[role="radio"]')[next]?.focus();
                      }}
                    >
                      {portraits.map((entry, index) => {
                        const selected = activePortrait === entry.id;
                        return (
                          <Tooltip key={entry.id} content={entry.name}>
                            <button
                              type="button"
                              role="radio"
                              aria-checked={selected}
                              aria-label={`${game.name}: ${entry.name}`}
                              tabIndex={index === stop ? 0 : -1}
                              className="portrait-choice"
                              data-selected={selected || undefined}
                              onClick={() => choose(entry.id)}
                            >
                              <GameLogo game={game} size={34} variant="coin" portrait={entry.id} />
                            </button>
                          </Tooltip>
                        );
                      })}
                    </div>
                  )}
                </li>
              );
            })}
          </ul>
        </SettingRow>
      )}
    </>
  );
}

/** Where an arrow, Home or End key moves a radio group's choice, or -1 for any other key. */
const RADIO_STEP: Record<string, number | undefined> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };
function radioKeyTarget(key: string, index: number, count: number): number {
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  const step = RADIO_STEP[key];
  return step === undefined ? -1 : (index + step + count) % count;
}

function GlyphPicker({ game, value, onChange }: { game: Game; value: GlyphId; onChange: (glyph: GlyphId) => void }) {
  return (
    <Popover.Root>
      <Popover.Trigger asChild>
        <button type="button" className="glyph-trigger" aria-label={`${game.name} symbol: ${GAME_GLYPHS[value].name}`}>
          <svg viewBox="0 0 24 24" aria-hidden>
            <path d={GAME_GLYPHS[value].d} fill="currentColor" fillRule="evenodd" />
          </svg>
          <span className="say">Symbol</span>
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          align="end"
          sideOffset={6}
          className="popover-motion z-50 rounded-ui-lg bg-popover p-2 shadow-float ring-1 ring-line-strong"
        >
          <Popover.RadioGroup className="glyph-grid" value={value} onValueChange={(next) => onChange(next as GlyphId)}>
            {GLYPH_IDS.map((id) => (
              <Popover.RadioItem key={id} value={id} className="glyph-option" aria-label={GAME_GLYPHS[id].name}>
                <GameLogo game={game} size={36} variant="symbol" glyph={id} />
              </Popover.RadioItem>
            ))}
          </Popover.RadioGroup>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
