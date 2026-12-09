import { useRef, useState } from 'react';
import { buildWrapUp, type WrapUp } from '@memoria/shared';
import { dismissWrapUp, useSession } from '../../session-focus';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { useGameLaunch, launchGame } from '../../game-launch';
import { isDesktopApp } from '../../desktop-host';
import { goToToday, openGame } from '../../workspace-navigation';
import { fmtDur } from '../../util';
import { Reveal } from '../primitives';
import { Btn, NumInput } from '../ui';
import { handOffNoticeFocus } from './leaving';
import '../../today.css';

/** The wrap-up of the session that just ended, or null once it is dismissed or too short. */
export function usePendingWrapUp(now: number): WrapUp | null {
  const pending = useSession((store) => store.pendingWrapUp);
  const state = useApp((store) => store.state);
  return pending ? buildWrapUp(state, pending.gameId, pending.startedAt, pending.endedAt, now) : null;
}

/** "Played 42m · Resin 120/200 (guess) · 2 dailies left". */
export function wrapUpLine(wrap: WrapUp): string {
  return [
    `Played ${fmtDur(wrap.durationMs)}`,
    wrap.energy &&
      `${wrap.energy.name} ${wrap.energy.value}/${wrap.energy.cap}${wrap.energy.guessed ? ' (guess)' : ''}`,
    wrap.dailiesLeft.length > 0
      ? `${wrap.dailiesLeft.length} ${wrap.dailiesLeft.length === 1 ? 'daily' : 'dailies'} left`
      : 'Dailies done',
  ]
    .filter(Boolean)
    .join(' · ');
}

function NextGame({ wrap }: { wrap: WrapUp }) {
  const target = useGameLaunch((store) => (wrap.next ? store.targets[wrap.next.gameId] : undefined));
  if (!wrap.next) return null;
  const next = wrap.next;
  return (
    <p className="today-wrapup-next">
      <span>{next.line}</span>
      {isDesktopApp() && target ? (
        <Btn size="sm" onClick={() => void launchGame(next.gameId)}>
          Launch
        </Btn>
      ) : (
        <Btn size="sm" onClick={() => openGame(next.gameId)}>
          Open
        </Btn>
      )}
    </p>
  );
}

/**
 * After a session of three minutes or more: what it left (the bar, the
 * dailies), quick fixes for both, the one game to look at next, and Looks right.
 */
export function WrapUpCard({ now }: { now: number }) {
  const pending = usePendingWrapUp(now);
  const [value, setValue] = useState('');
  // Looks right clears the wrap-up at once; the card keeps it while it folds away.
  const [leaving, setLeaving] = useState<WrapUp | null>(null);
  const cardRef = useRef<HTMLElement>(null);
  const wrap = pending ?? leaving;
  if (!wrap) return null;
  const looksRight = () => {
    handOffNoticeFocus(cardRef.current);
    setLeaving(wrap);
    dismissWrapUp();
  };
  const energy = wrap.energy;
  const saveEnergy = () => {
    const number = Number(value);
    if (!energy || value.trim() === '' || !Number.isFinite(number)) return;
    const undo = useApp.getState().dispatchAction({ kind: 'energy.set', resourceId: energy.resourceId, value: number });
    if (undo) useUI.getState().showUndo(`${energy.name} set`, () => useApp.getState().dispatchAction(undo));
    setValue('');
  };
  const tick = (taskId: string, periodKey: string, name: string) => {
    const undo = useApp.getState().dispatchAction({ kind: 'daily.complete', taskId, periodKey, done: true });
    if (undo) useUI.getState().showUndo(`${name} done`, () => useApp.getState().dispatchAction(undo));
  };
  return (
    <Reveal className="today-wrapup-reveal" open={pending != null} onClosed={() => setLeaving(null)}>
      <section ref={cardRef} className="today-wrapup" aria-labelledby="today-wrapup-heading" data-wrapup={wrap.gameId}>
        <h2 id="today-wrapup-heading" className="text-body font-semibold text-fg">
          {wrap.gameName} wrap-up
        </h2>
        <p className="text-meta text-muted">{wrapUpLine(wrap)}</p>
        {energy && !energy.fresh && (
          <form
            className="today-wrapup-row"
            onSubmit={(event) => {
              event.preventDefault();
              saveEnergy();
            }}
          >
            <NumInput
              aria-label={`${energy.name} now`}
              placeholder={String(energy.value)}
              value={value}
              min={0}
              max={energy.cap}
              onChange={(event) => setValue(event.target.value)}
            />
            <Btn size="sm" type="submit" disabled={value.trim() === ''}>
              Save {energy.name}
            </Btn>
          </form>
        )}
        {wrap.dailiesLeft.length > 0 && (
          <div className="today-wrapup-row" role="group" aria-label="Dailies left">
            {wrap.dailiesLeft.slice(0, 4).map((item) => (
              <Btn key={item.taskId} size="sm" onClick={() => tick(item.taskId, item.periodKey, item.name)}>
                ✓ {item.name}
              </Btn>
            ))}
          </div>
        )}
        <NextGame wrap={wrap} />
        <div className="today-wrapup-row">
          <Btn size="sm" kind="primary" onClick={looksRight} data-notice-dismiss>
            Looks right ✓
          </Btn>
        </div>
      </section>
    </Reveal>
  );
}

/**
 * The exit notice for a window that stayed in the background: Looks right
 * dismisses it, Review brings Today (and its wrap-up card) forward.
 */
export function WrapUpToast({ now }: { now: number }) {
  const wrap = usePendingWrapUp(now);
  if (!wrap) return null;
  return (
    <div className="today-wrapup-toast" role="status" aria-live="polite">
      <span className="min-w-0 flex-1">
        {wrap.gameName}: {wrapUpLine(wrap)}
      </span>
      <Btn size="sm" kind="primary" onClick={dismissWrapUp}>
        Looks right ✓
      </Btn>
      <Btn
        size="sm"
        onClick={() => {
          const pending = useSession.getState().pendingWrapUp;
          if (pending) useSession.setState({ pendingWrapUp: { ...pending, toast: false } });
          goToToday();
        }}
      >
        Review
      </Btn>
    </div>
  );
}
