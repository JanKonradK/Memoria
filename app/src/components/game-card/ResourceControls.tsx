import { useCallback, useMemo, type ReactNode } from 'react';
import type { AppState, Game, Snapshot } from '@memoria/shared';
import {
  bankCounterOf,
  bankedCounterIds,
  effectiveResourceKind,
  measuredSnapshot,
  projectEnergy,
} from '@memoria/shared';
import { gameInk, gameSupport } from '../../game-color';
import { useGround } from '../../theme';
import { passSession, type SessionNeed } from '../../session-focus';
import { EnergyRow } from '../EnergyRow';
import { Tooltip } from '../ui';
import type { GameControlActions } from './shared';

const CARD_RESOURCE_KINDS = new Set(['regen', 'weekly', 'counter']);

function gameResources(state: AppState, gameId: string) {
  return state.resources.filter((r) => r.gameId === gameId && !r.deleted).sort((a, b) => a.sort - b.sort);
}

/** One bar of a game's card, with what banks it. The quick card shows the game's first. */
export function EnergyControlRow({
  game,
  res,
  snap,
  now,
  localTz,
  setEnergy,
  note,
  need,
  pulse,
  counter,
  counterSnap,
  onCommitNext,
}: {
  game: Game;
  res: AppState['resources'][number];
  snap: Snapshot | undefined;
  /** The counter crafted from this bar (Condensed Resin), shown as its second row. */
  counter?: AppState['resources'][number];
  counterSnap?: Snapshot;
  now: number;
  localTz: string;
  setEnergy: GameControlActions['setEnergy'];
  /** When the reading was entered, only when it needs a look. */
  note?: ReactNode;
  need?: 'value' | 'reserve';
  pulse?: boolean;
  /** Enter in the value moves on, for a reading followed by more of the same game. */
  onCommitNext?: (reverse: boolean) => void;
}) {
  const ground = useGround();
  const projection = useMemo(() => projectEnergy(res, measuredSnapshot(res, snap), now, game), [game, now, res, snap]);
  const commit = useCallback(
    (value: number, reserve?: number) => setEnergy(res.id, value, reserve),
    [res.id, setEnergy],
  );
  const touched = useCallback(
    (part: 'value' | 'reserve') => passSession(game.id, part === 'value' ? 'energy' : 'reserve'),
    [game.id],
  );
  const counted = useMemo(
    () => (counter ? projectEnergy(counter, measuredSnapshot(counter, counterSnap), now, game) : null),
    [counter, counterSnap, game, now],
  );
  const counterId = counter?.id;
  const commitCounter = useCallback(
    (value: number) => {
      if (counterId) setEnergy(counterId, value);
    },
    [counterId, setEnergy],
  );
  const bank = useMemo(
    () =>
      counter && counted
        ? { res: counter, value: counted.hasSnapshot ? counted.value : null, onCommit: commitCounter }
        : undefined,
    [commitCounter, counted, counter],
  );
  return (
    <EnergyRow
      res={res}
      color={gameInk(game, ground)}
      reserveColor={gameSupport(game, ground)}
      proj={projection}
      reserve={projection.reserve ?? snap?.reserve}
      now={now}
      localTz={localTz}
      onCommit={commit}
      note={note}
      need={need}
      pulse={pulse}
      onTouched={touched}
      counter={bank}
      onCommitNext={onCommitNext}
    />
  );
}

export function ResourceControls({
  game,
  state,
  hidden,
  snaps,
  now,
  actions,
  reading,
  session,
}: {
  game: Game;
  state: AppState;
  /** Layout ids of rows the player hid: `resource:<id>` and `quick-spend`. */
  hidden: ReadonlySet<string>;
  snaps: Map<string, Snapshot>;
  now: number;
  actions: GameControlActions;
  reading?: { resourceId: string; label: ReactNode };
  /** A running game's next step, on the bar it starts with. */
  session?: { resourceId: string; need: SessionNeed; pulse: boolean };
}) {
  const resources = gameResources(state, game.id);
  const banked = bankedCounterIds(resources);
  const cardResources = resources.filter(
    (res) =>
      CARD_RESOURCE_KINDS.has(effectiveResourceKind(res)) && !hidden.has(`resource:${res.id}`) && !banked.has(res.id),
  );

  return (
    <>
      {cardResources.length > 0 && (
        <div data-section="resources" className="mt-3.5 space-y-3">
          {cardResources.map((res) => {
            const counter = bankCounterOf(res, resources);
            const shown = counter && !hidden.has(`resource:${counter.id}`) ? counter : undefined;
            return (
              <EnergyControlRow
                key={res.id}
                game={game}
                res={res}
                snap={snaps.get(res.id)}
                counter={shown}
                counterSnap={shown ? snaps.get(shown.id) : undefined}
                now={now}
                localTz={state.settings.localTz}
                setEnergy={actions.setEnergy}
                note={reading?.resourceId === res.id ? reading.label : undefined}
                need={
                  session?.resourceId === res.id && session.need !== 'dailies'
                    ? session.need === 'energy'
                      ? 'value'
                      : 'reserve'
                    : undefined
                }
                pulse={session?.pulse}
              />
            );
          })}
        </div>
      )}
      {!hidden.has('quick-spend') && <QuickSpendControls game={game} state={state} actions={actions} />}
    </>
  );
}

export function QuickSpendControls({
  game,
  state,
  actions,
}: {
  game: Game;
  state: AppState;
  actions: GameControlActions;
}) {
  const primaryEnergy = gameResources(state, game.id).find((res) => effectiveResourceKind(res) === 'regen');
  const quickChips = state.chips
    .filter((chip) => chip.gameId === game.id && !chip.deleted)
    .sort((a, b) => a.sort - b.sort);

  if (game.paused || !primaryEnergy || quickChips.length === 0) return null;

  return (
    <div
      className="mt-2 grid grid-cols-2 gap-1.5 sm:flex sm:flex-wrap"
      aria-label={`${game.name} quick energy adjustments`}
    >
      {quickChips.map((chip) => (
        <Tooltip key={chip.id} content={`${chip.delta > 0 ? '+' : ''}${chip.delta} ${primaryEnergy.name}`}>
          <button
            type="button"
            onClick={() => actions.adjustEnergy(primaryEnergy.id, chip.delta)}
            className="flex min-h-11 items-center justify-between gap-1 rounded-ui-lg bg-fill-2 px-3 py-2 text-meta font-semibold text-fg-soft ring-1 ring-line-hairline transition hover:bg-fill-3 hover:text-fg sm:inline-flex sm:justify-center fine:min-h-8 fine:py-1"
          >
            <span className="truncate">{chip.label}</span>{' '}
            <span className="shrink-0 tabular-nums text-muted">{chip.delta > 0 ? `+${chip.delta}` : chip.delta}</span>
          </button>
        </Tooltip>
      ))}
    </div>
  );
}
