import { useEffect, useState } from 'react';
import { type AppAction, type ChecklistItem } from '@memoria/shared';
import { isHoyolabLinked, useConnectors } from '../../connectors-state';
import type { HoyolabCheckInResult } from '../../desktop-host';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { Btn } from '../ui';
import { isHoyolabCheckIn } from '../CheckInClaim';

/** HoYoLAB asks for room between claims; one every five seconds stays well inside it. */
export const SWEEP_SPACING_MS = 5_000;

const wait = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));
const claimViaConnector = (gameId: string): Promise<HoyolabCheckInResult> =>
  import('../../connectors').then(({ claimHoyolabCheckIn }) => claimHoyolabCheckIn(gameId));

/** Open HoYoLAB check-ins of linked games, once per game. */
export function sweepTargets(items: readonly ChecklistItem[]): ChecklistItem[] {
  const seen = new Set<string>();
  return items.filter((item) => {
    if (item.done || !isHoyolabCheckIn(item) || !isHoyolabLinked(item.gameId) || seen.has(item.gameId)) return false;
    seen.add(item.gameId);
    return true;
  });
}

const CAPTCHA_MESSAGE = 'HoYoLAB asked for a check. Claim the rest on its page.';
/** How long the captcha note stays beside the button before it clears itself. */
export const SWEEP_NOTE_MS = 8_000;

/**
 * Claims each target's check-in in turn, `spacingMs` apart, ticking its daily
 * as it lands; a captcha or a lapsed sign-in stops it there. One Undo puts
 * back every tick. Shared by the Today button and the command palette.
 */
export async function sweepCheckIns(
  targets: readonly ChecklistItem[],
  {
    claim = claimViaConnector,
    delay = wait,
    spacingMs = SWEEP_SPACING_MS,
    onProgress,
  }: {
    claim?: (gameId: string) => Promise<HoyolabCheckInResult>;
    delay?: (ms: number) => Promise<void>;
    spacingMs?: number;
    onProgress?: (done: number) => void;
  } = {},
): Promise<{ claimed: number; stopped: 'captcha' | 'auth' | null }> {
  const undos: AppAction[] = [];
  let stopped: 'captcha' | 'auth' | null = null;
  for (const [index, item] of targets.entries()) {
    if (index > 0) await delay(spacingMs);
    const result = await claim(item.gameId).catch((): HoyolabCheckInResult => ({
      ok: false,
      status: 'failed',
      retcode: null,
      message: '',
    }));
    if (result.status === 'claimed' || result.status === 'already') {
      const undo = useApp
        .getState()
        .dispatchAction(
          { kind: 'daily.complete', taskId: item.taskId, periodKey: item.periodKey, done: true },
          { via: 'connector', provider: 'hoyolab' },
        );
      if (undo) undos.push(undo);
      onProgress?.(index + 1);
      continue;
    }
    if (result.status === 'auth' || result.status === 'captcha') {
      stopped = result.status;
      break;
    }
  }
  if (undos.length)
    useUI
      .getState()
      .showUndo(`Claimed ${undos.length} check-in${undos.length === 1 ? '' : 's'}`, () =>
        undos.forEach((undo) => useApp.getState().dispatchAction(undo)),
      );
  return { claimed: undos.length, stopped };
}

type SweepState =
  { kind: 'idle'; message?: string } | { kind: 'busy'; done: number; total: number } | { kind: 'reconnect' };

/**
 * One press claims every linked game's HoYoLAB check-in, in turn and spaced
 * out. A captcha stops the sweep where it is; a lapsed sign-in turns the
 * button into Reconnect. Every claim ticks its daily, all under one Undo.
 */
export function SweepButton({
  items,
  claim = claimViaConnector,
  delay = wait,
  spacingMs = SWEEP_SPACING_MS,
}: {
  items: readonly ChecklistItem[];
  /** The claim itself; tests pass their own. */
  claim?: (gameId: string) => Promise<HoyolabCheckInResult>;
  delay?: (ms: number) => Promise<void>;
  spacingMs?: number;
}) {
  // Re-read the targets when the sign-in or the links change.
  useConnectors((store) => store.status);
  const [state, setState] = useState<SweepState>({ kind: 'idle' });
  const targets = sweepTargets(items);
  const note = state.kind === 'idle' ? state.message : undefined;
  useEffect(() => {
    if (!note) return;
    const timer = window.setTimeout(() => setState({ kind: 'idle' }), SWEEP_NOTE_MS);
    return () => window.clearTimeout(timer);
  }, [note]);
  if (state.kind === 'reconnect')
    return (
      <Btn size="sm" onClick={() => useUI.getState().openSettings('connections')}>
        Reconnect
      </Btn>
    );
  const message = note;
  if (!targets.length && state.kind === 'idle' && !message) return null;

  const run = async () => {
    setState({ kind: 'busy', done: 0, total: targets.length });
    const result = await sweepCheckIns(targets, {
      claim,
      delay,
      spacingMs,
      onProgress: (done) => setState({ kind: 'busy', done, total: targets.length }),
    });
    setState(
      result.stopped === 'auth'
        ? { kind: 'reconnect' }
        : { kind: 'idle', ...(result.stopped === 'captcha' ? { message: CAPTCHA_MESSAGE } : {}) },
    );
  };

  return (
    <span className="today-sweep">
      {(targets.length > 0 || state.kind === 'busy') && (
        <Btn
          size="sm"
          kind="primary"
          className="today-sweep-btn"
          disabled={state.kind === 'busy'}
          onClick={() => void run()}
          data-sweep
        >
          {state.kind === 'busy'
            ? `Claiming ${Math.min(state.done + 1, state.total)}/${state.total}…`
            : `Claim all (${targets.length})`}
        </Btn>
      )}
      {message && (
        <span role="status" className="text-caption text-warn-fg">
          {message}
        </span>
      )}
    </span>
  );
}
