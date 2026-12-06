import type { ReactNode } from 'react';
import { nextDailyReset, safeUntilVerdict, type Game, type SafeVerdict } from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { useDerived } from '../../selectors';
import { gameInk } from '../../game-color';
import { useGround } from '../../theme';
import { openGame } from '../../workspace-navigation';
import { Meter, Pill } from '../primitives';
import { Btn, Segmented } from '../ui';
import { gameAccountTag, rosterGames, useIdentityColors } from '../roster';
import { railCountdown } from '../shell/rail-countdown';
import { useContextMenu } from './ContextMenu';

/** The other accounts of the same game: the same preset, or the same name for a custom game. */
export function sameGameAccounts(game: Game, roster: readonly Game[]): Game[] {
  const kind = game.presetKey ?? game.name;
  return roster.filter((item) => !item.deleted && (item.presetKey ?? item.name) === kind);
}

/** Spends from a bar with one press, with Undo; the press's id keeps a replay from spending twice. */
export function spendWithUndo(resourceId: string, amount: number, text: string): void {
  const undo = useApp.getState().dispatchAction({
    kind: 'energy.spend',
    resourceId,
    amount,
    opId: `${resourceId}:${Date.now()}:${Math.random().toString(36).slice(2, 8)}`,
  });
  if (undo) useUI.getState().showUndo(text, () => useApp.getState().dispatchAction(undo));
}

/** The strip's verdict: maintenance (with the spend that saves the bar), or how long the game is safe. */
export function StripVerdict({ verdict }: { verdict: SafeVerdict }) {
  const maint = verdict.kind === 'maintenance' ? verdict.maintenance : null;
  const tone = maint || verdict.kind === 'caps-now' ? 'warn' : 'neutral';
  return (
    <span className="ws-strip-fact ws-strip-verdict" data-verdict={verdict.kind}>
      <Pill variant={tone}>{verdict.label}</Pill>
      {maint?.kind === 'overcap' && (
        <Btn
          size="sm"
          aria-label={`Spend ${maint.spendNeeded} ${maint.resourceName} before maintenance`}
          onClick={() =>
            spendWithUndo(maint.resourceId, maint.spendNeeded, `Spent ${maint.spendNeeded} ${maint.resourceName}`)
          }
        >
          −{maint.spendNeeded}
        </Btn>
      )}
    </span>
  );
}

/**
 * One game at a glance, above a page scoped to it: its energy and reserve, the
 * next reset, a verdict slot (maintenance, safe until), its other accounts and
 * the drawer that holds everything else.
 */
export function GameStrip({
  gameId,
  now,
  onOpenDrawer,
  onSwitchAccount,
  verdict,
}: {
  gameId: string;
  now: number;
  onOpenDrawer: () => void;
  onSwitchAccount?: (gameId: string) => void;
  /** Overrides the strip's own Maintenance or Safe-until verdict; null hides it. */
  verdict?: ReactNode;
}) {
  const games = useApp((store) => store.state.games);
  const colors = useIdentityColors(games);
  const ground = useGround();
  const derived = useDerived(now);
  const roster = rosterGames(games);
  const game = roster.find((item) => item.id === gameId);
  const menu = useContextMenu<HTMLDivElement>(
    () =>
      game
        ? {
            label: game.name,
            items: [
              { id: 'drawer', label: 'Open drawer', onSelect: onOpenDrawer },
              { id: 'game', label: `Open ${game.name}`, onSelect: () => openGame(game.id) },
              {
                id: 'edit',
                label: 'Edit game',
                onSelect: () => useUI.getState().openSheet({ kind: 'game', gameId: game.id }),
              },
            ],
          }
        : null,
    { disabled: !game },
  );
  if (!game) return null;
  const tinted = { ...game, ...(colors[game.id] ?? {}) };
  const { resource, projection, bank } = derived.primaryEnergy(game.id);
  const accounts = sameGameAccounts(game, roster);
  const reset = railCountdown(nextDailyReset(game, now) - now);
  const ink = gameInk(tinted, ground);
  const auto = verdict === undefined ? safeUntilVerdict(derived.state, game, now) : null;

  return (
    <div className="ws-strip" role="group" aria-label={`${game.name} at a glance`} {...menu}>
      {resource && projection && (
        <div className="ws-strip-energy">
          <span className="ws-strip-figure">
            <span className="numeral">
              {projection.value}/{resource.cap}
            </span>
            <span className="text-muted">{resource.name}</span>
            {bank && bank.value != null && (
              <span className="ws-strip-reserve numeral">
                + {bank.value} {bank.label}
              </span>
            )}
          </span>
          <Meter
            value={projection.precise}
            max={resource.cap}
            color={ink}
            label={resource.name}
            aria-valuenow={projection.value}
          />
        </div>
      )}
      <span className="ws-strip-fact">
        Reset <span className="numeral">{reset.short}</span>
      </span>
      {verdict === undefined ? auto && <StripVerdict verdict={auto} /> : verdict}
      <div className="ws-strip-end">
        {accounts.length > 1 && onSwitchAccount && (
          <Segmented
            ariaLabel="Account"
            value={game.id}
            onChange={onSwitchAccount}
            options={accounts.map((item) => ({
              value: item.id,
              label: gameAccountTag(item, roster, now) || item.name,
            }))}
          />
        )}
        <Btn size="sm" onClick={onOpenDrawer} aria-keyshortcuts="G">
          Drawer
        </Btn>
      </div>
    </div>
  );
}
