import type { Game } from '@memoria/shared';
import { useDerived } from '../../selectors';
import { GameControls } from '../GameCard';

/** The drawer's Resources: the game's own card, energy and resources first, as Track shows them. */
export function DrawerResources({ game, now }: { game: Game; now: number }) {
  const entry = useDerived(now).entryById.get(game.id);
  if (!entry) return null;
  return <GameControls entry={entry} now={now} />;
}
