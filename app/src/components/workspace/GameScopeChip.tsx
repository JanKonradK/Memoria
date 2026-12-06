import * as Menu from '@radix-ui/react-dropdown-menu';
import type { Game } from '@memoria/shared';
import { useApp } from '../../store';
import { useDerived } from '../../selectors';
import { GameLogo } from '../GameLogo';
import { MENU, MENU_ITEM } from '../notes/NoteCard';
import { gameAccountTag, rosterGames, useIdentityColors } from '../roster';
import { Chevron } from '../primitives';
import { railCountdown, type RailTone } from '../shell/rail-countdown';

/** How soon a game next needs the player, as the rail shows it; null when nothing is due. */
export function useScopeTones(now: number): (gameId: string) => RailTone | null {
  const derived = useDerived(now);
  return (gameId) => {
    const at = derived.entryById.get(gameId)?.next?.at;
    return at == null ? null : railCountdown(at - now).tone;
  };
}

const TONE_WORDS: Record<RailTone, string> = { now: 'due within 2 hours', soon: 'due within 8 hours', later: '' };

function gameLabel(game: Game, roster: readonly Game[], now: number) {
  const account = gameAccountTag(game, roster, now);
  return { name: game.name, account, full: account ? `${game.name}, ${account}` : game.name };
}

/**
 * Which game Today, Backlog and Calendar show: every game, or one. It sits in
 * each page's bar and is the page's own choice; the Calendar's hidden lanes
 * stay a separate, per-lane choice.
 */
export function GameScopeChip({
  value,
  onChange,
  now,
  label = 'Games shown',
  className = '',
}: {
  /** The game shown, or null for every game. */
  value: string | null;
  onChange: (gameId: string | null) => void;
  now: number;
  label?: string;
  className?: string;
}) {
  const games = useApp((store) => store.state.games);
  const colors = useIdentityColors(games);
  const toneOf = useScopeTones(now);
  const roster = rosterGames(games);
  const chosen = value ? roster.find((game) => game.id === value) : undefined;
  const chosenLabel = chosen ? gameLabel(chosen, roster, now) : null;
  const tone = chosen ? toneOf(chosen.id) : null;
  const tinted = (game: Game) => ({ ...game, ...(colors[game.id] ?? {}) });

  return (
    <Menu.Root>
      <Menu.Trigger asChild>
        <button
          type="button"
          className={`ws-scope ${className}`}
          aria-label={`${label}: ${chosenLabel?.full ?? 'All games'}${tone && TONE_WORDS[tone] ? `, ${TONE_WORDS[tone]}` : ''}`}
        >
          {chosen && chosenLabel ? (
            <>
              <GameLogo game={tinted(chosen)} size={20} />
              <span className="ws-scope-name">{chosenLabel.name}</span>
              {chosenLabel.account && <span className="ws-scope-account">{chosenLabel.account}</span>}
              {tone && tone !== 'later' && <span className="ws-dot" data-tone={tone} aria-hidden />}
            </>
          ) : (
            <span className="ws-scope-name">All</span>
          )}
          <Chevron open={false} className="ws-scope-chevron text-muted" />
        </button>
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Content align="start" sideOffset={6} className={MENU}>
          <Menu.RadioGroup value={chosen?.id ?? ''} onValueChange={(next) => onChange(next || null)}>
            <Menu.RadioItem value="" className={MENU_ITEM}>
              All games
            </Menu.RadioItem>
            {roster.map((game) => {
              const names = gameLabel(game, roster, now);
              const itemTone = toneOf(game.id);
              return (
                <Menu.RadioItem key={game.id} value={game.id} className={MENU_ITEM}>
                  <GameLogo game={tinted(game)} size={20} />
                  <span className="truncate">{names.name}</span>
                  {names.account && <span className="ws-scope-account">{names.account}</span>}
                  {itemTone && itemTone !== 'later' && (
                    <span className="ws-dot ml-auto" data-tone={itemTone} aria-label={TONE_WORDS[itemTone]} />
                  )}
                </Menu.RadioItem>
              );
            })}
          </Menu.RadioGroup>
        </Menu.Content>
      </Menu.Portal>
    </Menu.Root>
  );
}
