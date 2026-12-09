import { useEffect, useRef, useState, type CSSProperties } from 'react';
import {
  EVENT_STEPS,
  eventPartsDone,
  eventRef,
  morningOf,
  shownEnd,
  type EnergyBank,
  type EnergyStep,
  type EventStep,
  type Game,
  type TaskStep,
  type TodayStep,
  type TodayStepGroup,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { haptic } from '../../hooks';
import { useHoldStep } from '../../hold';
import { useScrub } from '../../scrub';
import { SwipeRow, type SwipeAction } from '../../swipe-row';
import { clamp, intOr } from '../../util';
import { passSession } from '../../session-focus';
import { openGame } from '../../workspace-navigation';
import { ValueStepper } from '../EnergyRow';
import { togglePinned } from '../EventPeek';
import { EventTick } from '../GameCard';
import { GameLogo } from '../GameLogo';
import { NightMark } from '../NightMark';
import { Pill, Tick } from '../primitives';
import { Tooltip } from '../ui';
import { useCheckInClaim } from '../CheckInClaim';
import { useContextMenu, type ContextMenuEntry } from '../workspace/ContextMenu';
import { cadenceNoun, countdown, hhmm, stepTone } from './step-format';
import { isEventDone } from '../../event-status';

export interface StepGame {
  game: Game;
  /** The game's identity colours applied, for its logo. */
  logo: Game;
  ink: string;
  /** The ink lifted to body-text contrast on the card, for names and figures. */
  text: string;
  /** Which account this is, where the roster holds the game more than once; else empty. */
  account: string;
}

/** The game's name with its account, for a screen reader or a tooltip: "Genshin Impact (EU)". */
export function gameWithAccount(game: StepGame, short = false): string {
  const name = short ? game.game.short : game.game.name;
  return game.account ? `${name} (${game.account})` : name;
}

/**
 * Enter in a reading moves to the next reading in the list (Shift: the one
 * before), the way a form moves through its fields. At either end it stays put
 * and selects the figure again, ready for a correction.
 */
export function focusNextReading(from: HTMLElement | null, reverse: boolean): void {
  const list = from?.closest('.today-steps');
  if (!from || !list) return;
  const inputs = [...list.querySelectorAll<HTMLInputElement>('.energy-value-input')];
  const at = inputs.indexOf(from as HTMLInputElement);
  const next = inputs[at + (reverse ? -1 : 1)] ?? (from as HTMLInputElement);
  if (next !== from) next.focus();
  next.select();
}

/** 1,240 → 1.2k: a reserve's figure has to fit under the reading. */
export function compactCount(value: number): string {
  if (value < 1000) return String(value);
  const k = value / 1000;
  return `${k >= 10 ? Math.round(k) : Math.floor(k * 10) / 10}k`;
}

/** "Reserve" for a reserve; a crafted stock's first word, "Condensed". */
function bankTag(bank: EnergyBank): string {
  return bank.kind === 'reserve' ? 'Reserve' : (bank.label.split(/\s+/)[0] ?? bank.label);
}

/**
 * What banks the bar's overflow, right under its reading and paired with it:
 * a reserve fills while the bar is capped; a crafted stock (Condensed Resin)
 * waits to be made. Read-only here; the game's page enters it.
 */
export function BankMeter({ bank, owner }: { bank: EnergyBank; owner: string }) {
  const figure = bank.value == null ? '—' : compactCount(bank.value);
  return (
    <Tooltip content={`${bank.label} for ${owner}`}>
      <span className="today-step-bank" data-full={bank.full || undefined}>
        <span aria-hidden className="today-step-bank-figure numeral">
          {bankTag(bank)} <b>{figure}</b>/{compactCount(bank.cap)}
        </span>
        <span className="sr-only">
          {bank.label}: {bank.value == null ? 'not read yet' : `${bank.value} of ${bank.cap}`}
        </span>
      </span>
    </Tooltip>
  );
}

/** A press on the tray must not take focus from the field it changes: the keyboard stays up. */
const keepFocus = (event: { preventDefault: () => void }) => event.preventDefault();
const TRAY_STEPS = [-10, -1, 1, 10] as const;

function TrayStepChip({ delta, name, onStep }: { delta: number; name: string; onStep: (delta: number) => void }) {
  const hold = useHoldStep(onStep);
  const pending = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const gesture = useRef<{ x: number; y: number; stepped: boolean; cancelled: boolean } | null>(null);
  const stop = () => {
    clearTimeout(pending.current);
    hold.clear();
  };
  useEffect(() => () => clearTimeout(pending.current), []);
  return (
    <button
      type="button"
      className="today-step-chip numeral"
      data-hold-step=""
      data-holding={hold.holding || undefined}
      aria-label={`${delta > 0 ? 'Increase' : 'Decrease'} ${name} by ${Math.abs(delta)}`}
      onMouseDown={keepFocus}
      onPointerDown={(e) => {
        keepFocus(e);
        if (!e.isPrimary || e.button !== 0) return;
        stop();
        const press = { x: e.clientX, y: e.clientY, stepped: false, cancelled: false };
        gesture.current = press;
        if (e.pointerType === 'mouse') {
          press.stepped = true;
          hold.start(delta);
        } else {
          pending.current = setTimeout(() => {
            press.stepped = true;
            hold.start(delta);
          }, 280);
        }
      }}
      onPointerMove={(e) => {
        const press = gesture.current;
        if (press && Math.hypot(e.clientX - press.x, e.clientY - press.y) > 10) {
          press.cancelled = true;
          stop();
        }
      }}
      onPointerUp={stop}
      onPointerLeave={stop}
      onPointerCancel={() => {
        if (gesture.current) gesture.current.cancelled = true;
        stop();
      }}
      onClick={(e) => {
        const press = gesture.current;
        if (e.detail === 0 || !press || (!press.stepped && !press.cancelled)) onStep(delta);
        gesture.current = null;
      }}
    >
      {delta > 0 ? `+${delta}` : `−${-delta}`}
    </button>
  );
}

/**
 * The bar's value, as the card enters it: type it, or step it by one. The ±1
 * buttons show on hover and focus. Entry follows EnergyRow: Enter commits even
 * an unchanged value (a fresh reading), a blur commits only a real edit, Escape
 * throws the draft away, and A/S/D/F step it.
 *
 * The reading has no box of its own: borderless at rest, a soft fill under a
 * pointer, an accent underline while it is typed in. What banks the bar sits
 * right under it, so the two read as one pair.
 *
 * On a phone the ± buttons never squeeze in beside the reading, which shifted
 * the row sideways as it took focus. While the field has focus a tray opens
 * under the row instead: ±10 and ±1, then 0 and Full, set apart.
 */
function EnergyControl({
  step,
  game,
  ink,
  tray,
}: {
  step: EnergyStep;
  game: Game;
  ink: string;
  /** Narrow rows: steps and quick values in a tray under the row while the field has focus. */
  tray: boolean;
}) {
  const setEnergy = useApp((store) => store.setEnergy);
  const [draft, setDraft] = useState<string | null>(null);
  const [editing, setEditing] = useState(false);
  const trayRef = useRef<HTMLDivElement>(null);
  const edit = useRef({ dirty: false, cancelled: false });
  const live = useRef(step.value);
  useEffect(() => {
    live.current = step.value;
  }, [step.value]);
  const shown = draft ?? (step.unmeasured ? '' : String(step.value));
  const field = useRef<HTMLSpanElement>(null);
  // Without a reserve figure the store carries the projected reserve over, so it is kept.
  const commit = (value: number) => {
    setEnergy(step.resourceId, clamp(Math.round(value), 0, step.cap));
    passSession(game.id, 'energy');
    setDraft(null);
    edit.current.dirty = false;
  };
  // Dragging sideways across the reading moves it: the row's width is the whole bar.
  const scrub = useScrub({
    cap: step.cap,
    value: step.value,
    mode: 'relative',
    measure: (zone) => zone.closest<HTMLElement>('.today-step'),
    onDraft: (value) => setDraft(String(value)),
    onCommit: (value) => commit(value),
    onCancel: () => setDraft(null),
  });
  const stepBy = (delta: number) =>
    commit((draft != null && draft !== '' ? intOr(draft, live.current) : live.current) + delta);
  // Focus leaving for the tray keeps it open; leaving both closes it.
  const stillHere = (next: EventTarget | null) =>
    next instanceof Node && (Boolean(trayRef.current?.contains(next)) || Boolean(field.current?.contains(next)));
  return (
    <>
      <span className="today-step-ctl">
        <span ref={field} className="today-step-energy" {...scrub}>
          <ValueStepper
            value={shown}
            placeholder={step.unmeasured ? '—' : undefined}
            cap={step.cap}
            color={ink}
            label={step.name}
            ariaLabel={`${step.name} current value`}
            valueClassName="text-title font-bold leading-none"
            onStep={stepBy}
            onBeginEdit={() => {
              setEditing(true);
              edit.current = { dirty: false, cancelled: false };
              setDraft(step.unmeasured ? '' : String(live.current));
            }}
            onDraft={(text) => {
              edit.current.dirty = true;
              setDraft(text);
            }}
            onCommit={() => {
              // An empty field on a bar never read has nothing to save.
              if (step.unmeasured && shown === '') setDraft(null);
              else commit(intOr(shown, live.current));
            }}
            onCommitNext={(reverse) =>
              focusNextReading(field.current?.querySelector<HTMLElement>('.energy-value-input') ?? null, reverse)
            }
            onCancel={() => {
              edit.current.cancelled = true;
              setDraft(null);
            }}
            onEndEdit={(event) => {
              const { cancelled, dirty } = edit.current;
              if (!cancelled && dirty && draft != null && draft !== '' && intOr(draft, -1) !== live.current) {
                commit(intOr(draft, live.current));
              } else setDraft(null);
              edit.current = { dirty: false, cancelled: false };
              if (!stillHere(event?.relatedTarget ?? null)) setEditing(false);
            }}
          />
          {step.bank && <BankMeter bank={step.bank} owner={step.name} />}
        </span>
      </span>
      {tray && editing && (
        <div
          ref={trayRef}
          className="today-step-tray"
          role="group"
          aria-label={`${step.name} quick changes`}
          onBlur={(event) => {
            if (!stillHere(event.relatedTarget)) setEditing(false);
          }}
        >
          {TRAY_STEPS.map((delta) => (
            <TrayStepChip key={delta} delta={delta} name={step.name} onStep={stepBy} />
          ))}
          <span aria-hidden className="today-step-tray-rule" />
          <button
            type="button"
            className="today-step-chip"
            data-quick-set
            aria-label={`${step.name} to 0`}
            onPointerDown={keepFocus}
            onMouseDown={keepFocus}
            onClick={() => runWithUndo(`${step.name} set to 0`, () => commit(0))}
          >
            0
          </button>
          <button
            type="button"
            className="today-step-chip"
            data-quick-set
            aria-label={`${step.name} full`}
            onPointerDown={keepFocus}
            onMouseDown={keepFocus}
            onClick={() => runWithUndo(`${step.name} set to full`, () => commit(step.cap))}
          >
            Full
          </button>
        </div>
      )}
    </>
  );
}

/**
 * Records a reversible task reset or timer restart under an Undo toast,
 * matching the card's batch-action Undo affordance.
 */
function runWithUndo(label: string, run: () => void): void {
  const before = useApp.getState?.()?.history?.journal?.at(-1)?.id;
  run();
  const actionId = useApp.getState?.()?.history?.journal?.at(-1)?.id;
  if (actionId && actionId !== before) {
    useUI.getState().showUndo(label, () => useApp.getState().undoActivity(actionId));
  }
}

function TaskControl({ step, ink, what, now }: { step: TaskStep; ink: string; what: string; now: number }) {
  const setTaskDone = useApp((store) => store.setTaskDone);
  const setTaskCount = useApp((store) => store.setTaskCount);
  const restartTaskTimer = useApp((store) => store.restartTaskTimer);
  const advanceTaskTimer = useApp((store) => store.advanceTaskTimer);
  const { item } = step;
  const checkIn = useCheckInClaim(item, setTaskDone);
  if (item.mode === 'count') {
    return (
      <span className="today-step-count">
        <span className="numeral text-meta font-semibold text-fg-soft" aria-hidden>
          {item.countDone}/{item.countTarget}
        </span>
        <button
          type="button"
          className="today-step-tick"
          aria-label={`${what}: ${item.countDone} of ${item.countTarget} done${item.done ? ', complete — press to reset' : ', press to mark one more'}`}
          onClick={() => {
            haptic();
            if (item.done) {
              runWithUndo(`${what} reset`, () => setTaskCount(item.taskId, item.periodKey, 0));
            } else {
              setTaskCount(item.taskId, item.periodKey, Math.min(item.countTarget, item.countDone + 1));
            }
          }}
        >
          <Tick
            checked={item.done}
            segments={{ current: item.countDone, total: item.countTarget }}
            color={ink}
            className="today-tick-face"
            checkEnter="auto"
          />
        </button>
      </span>
    );
  }
  if (item.mode === 'timer') {
    const stepped = item.timerRunning && item.timerStepMinutes != null;
    const left = item.timerEndsAt != null ? item.timerEndsAt - now : 0;
    const total = item.timerDurationMinutes * 60_000;
    return (
      <button
        type="button"
        className="today-step-tick"
        aria-label={`${what}: ${stepped ? 'take time off the timer' : item.timerReady && !item.done ? 'collect and resend' : item.done ? 'collected — resend again now' : 'mark collected and resent'}`}
        aria-pressed={item.done}
        onClick={() => {
          haptic();
          if (stepped) advanceTaskTimer(item.taskId, item.periodKey, item.timerStepMinutes ?? 0);
          else {
            runWithUndo(item.done ? `${what} restarted` : `${what} timer started`, () =>
              restartTaskTimer(item.taskId, item.periodKey),
            );
          }
        }}
      >
        <Tick
          checked={item.done}
          fraction={!item.done && item.timerRunning && total > 0 ? clamp(1 - left / total, 0, 1) : undefined}
          color={ink}
          className="today-tick-face"
          checkEnter="auto"
        />
      </button>
    );
  }
  if (item.link && checkIn.available) {
    // A linked HoYoLAB check-in: the tick claims it; a failure says why and offers the page.
    return (
      <span className="today-step-count">
        {checkIn.failure && (
          <>
            <Pill variant={checkIn.failure.tone}>{checkIn.failure.label}</Pill>
            <span role="status" className="sr-only">
              {checkIn.failure.message}
            </span>
            <a
              href={item.link}
              target="_blank"
              rel="noreferrer"
              aria-label={`Open ${what}`}
              className="min-h-11 content-center px-1 text-meta font-semibold text-accent-fg underline underline-offset-4 fine:min-h-8"
            >
              Open ↗
            </a>
          </>
        )}
        <button
          type="button"
          className="today-step-tick"
          aria-label={checkIn.busy ? `Claiming ${what}` : `Claim ${what}`}
          aria-busy={checkIn.busy}
          disabled={checkIn.busy}
          onClick={() => {
            haptic();
            checkIn.claim();
          }}
        >
          <Tick checked={false} color={ink} className="today-tick-face" checkEnter="auto" />
        </button>
      </span>
    );
  }
  return (
    <button
      type="button"
      className="today-step-tick"
      aria-label={`Mark ${what} done`}
      aria-pressed={item.done}
      onClick={() => {
        haptic();
        setTaskDone(item.taskId, item.periodKey, !item.done);
      }}
    >
      <Tick checked={item.done} color={ink} className="today-tick-face" checkEnter="auto" />
    </button>
  );
}

function EventControl({ step, ink }: { step: EventStep; ink: string }) {
  return <SingleEventTick event={step.event} ink={ink} />;
}

function SingleEventTick({ event, ink }: { event: EventStep['event']; ink: string }) {
  const toggleEventDone = useApp((store) => store.toggleEventDone);
  const done = useApp((store) => isEventDone(store.state, event));
  return (
    <button
      type="button"
      className="today-step-tick"
      aria-label={`Mark ${event.name} done`}
      aria-pressed={done}
      onClick={() => {
        haptic();
        toggleEventDone(event.id);
      }}
    >
      {/* Partly done shows as a part-filled ring; a tap still means done, or not done. */}
      <EventTick ticked={eventPartsDone(event)} total={EVENT_STEPS} color={ink} className="today-tick-face" />
    </button>
  );
}

/** The swipes a step answers: right completes, left takes back. Energy has neither; it scrubs. */
function useStepSwipes(step: TodayStep): { right: SwipeAction | null; left: SwipeAction | null } {
  const setTaskDone = useApp((store) => store.setTaskDone);
  const setTaskCount = useApp((store) => store.setTaskCount);
  const restartTaskTimer = useApp((store) => store.restartTaskTimer);
  const advanceTaskTimer = useApp((store) => store.advanceTaskTimer);
  const setEventProgress = useApp((store) => store.setEventProgress);
  const questMarks = useApp((store) => store.state.questMarks);
  if (step.kind === 'energy') return { right: null, left: null };
  if (step.kind === 'event') {
    const { event } = step;
    const done = isEventDone({ questMarks }, event);
    const set = (to: 'done' | 'none') => () => setEventProgress(event.id, to);
    return {
      right: done ? null : { label: 'Done', run: set('done') },
      left: done ? { label: 'Not done', run: set('none') } : null,
    };
  }
  const { item } = step;
  if (item.mode === 'count') {
    return {
      right: item.done
        ? null
        : {
            label: '+1',
            run: () => setTaskCount(item.taskId, item.periodKey, Math.min(item.countTarget, item.countDone + 1)),
          },
      left:
        item.countDone > 0
          ? { label: '−1', run: () => setTaskCount(item.taskId, item.periodKey, Math.max(0, item.countDone - 1)) }
          : null,
    };
  }
  if (item.mode === 'timer') {
    const stepped = item.timerRunning && item.timerStepMinutes != null;
    return {
      right: stepped
        ? { label: 'Sooner', run: () => advanceTaskTimer(item.taskId, item.periodKey, item.timerStepMinutes ?? 0) }
        : {
            label: item.done ? 'Resend' : 'Collect',
            run: () =>
              runWithUndo(item.done ? `${item.name} restarted` : `${item.name} timer started`, () =>
                restartTaskTimer(item.taskId, item.periodKey),
              ),
          },
      left: null,
    };
  }
  return {
    right: item.done ? null : { label: 'Done', run: () => setTaskDone(item.taskId, item.periodKey, true) },
    left: item.done ? { label: 'Not done', run: () => setTaskDone(item.taskId, item.periodKey, false) } : null,
  };
}

/** What the step is: the thing itself, never an instruction. Its figures say the rest. */
export function stepWhat(step: TodayStep): string {
  if (step.kind === 'energy') return step.name;
  if (step.kind === 'event') return step.event.name;
  return step.item.name;
}

/**
 * The few words under the step, only where the row's own figures do not
 * already say it: the time sits in the capsule, the reset in its group's title,
 * the reading and its bank at the row's end. An energy bar speaks only when it
 * is full or has never been read.
 */
function stepWhy(step: TodayStep, group: TodayStepGroup): string {
  if (step.kind === 'energy') {
    if (step.unmeasured) return 'not read yet';
    return step.full ? 'Full' : '';
  }
  if (step.kind === 'event') return step.more >= 5 ? `ends · +${step.more}` : 'ends';
  return group.kind === 'reset' ? '' : cadenceNoun(step.item.cadence, 1);
}

export function StepRow({
  step,
  group,
  game,
  now,
  zone,
  settings,
  compact,
}: {
  step: TodayStep;
  group: TodayStepGroup;
  index?: number;
  game: StepGame;
  now: number;
  zone: string;
  settings: Parameters<typeof stepTone>[2];
  compact: boolean;
}) {
  const what = stepWhat(step);
  const why = stepWhy(step, group);
  const subtitle =
    step.kind === 'energy' ? why : why || (step.kind === 'event' ? 'Limited event' : cadenceNoun(step.item.cadence, 1));
  const left = step.at - now;
  const whenId = `today-step-when-${step.key}`;
  const tone = stepTone(step, group, settings, now);
  const swipes = useStepSwipes(step);
  const unmeasured = step.kind === 'energy' && step.unmeasured === true;
  const morning = morningOf(settings);
  const menu = useContextMenu<HTMLLIElement>(() => {
    const items: ContextMenuEntry[] = [];
    const ui = useUI.getState();
    const store = useApp.getState();
    const openLinks: ContextMenuEntry[] = [
      { kind: 'separator', id: 'sep-nav' },
      {
        id: 'drawer',
        label: `Open ${game.game.short || game.game.name} drawer`,
        onSelect: () => ui.openDrawer(game.game.id),
      },
      { id: 'game', label: `Open ${game.game.name}`, onSelect: () => openGame(game.game.id) },
    ];
    if (step.kind === 'energy') {
      const setReading = (value: number, text: string) =>
        runWithUndo(text, () => {
          store.setEnergy(step.resourceId, value);
          passSession(game.game.id, 'energy');
        });
      items.push(
        {
          id: 'enter',
          label: 'Enter reading',
          onSelect: () => {
            const input = document.querySelector<HTMLInputElement>(
              `[data-step="${CSS.escape(step.key)}"] .energy-value-input`,
            );
            input?.focus();
            input?.select();
          },
        },
        { id: 'zero', label: '0', onSelect: () => setReading(0, `${step.name} set to 0`) },
        {
          id: 'full',
          label: `Full ${step.cap}`,
          onSelect: () => setReading(step.cap, `${step.name} set to full`),
        },
        ...openLinks,
      );
    } else if (step.kind === 'task') {
      const { item } = step;
      if (item.mode === 'count') {
        items.push({
          id: 'count',
          label: item.done ? `Reset ${what}` : `+1 ${what} (${item.countDone + 1}/${item.countTarget})`,
          onSelect: () =>
            item.done
              ? runWithUndo(`${what} reset`, () => store.setTaskCount(item.taskId, item.periodKey, 0))
              : store.setTaskCount(item.taskId, item.periodKey, Math.min(item.countTarget, item.countDone + 1)),
        });
      } else if (item.mode === 'timer') {
        const stepped = item.timerRunning && item.timerStepMinutes != null;
        items.push({
          id: 'timer',
          label: stepped
            ? `Take ${item.timerStepMinutes}m off timer`
            : item.done
              ? 'Restart timer'
              : 'Collect & resend',
          onSelect: () => {
            if (stepped) store.advanceTaskTimer(item.taskId, item.periodKey, item.timerStepMinutes ?? 0);
            else
              runWithUndo(item.done ? `${what} restarted` : `${what} timer started`, () =>
                store.restartTaskTimer(item.taskId, item.periodKey),
              );
          },
        });
      } else {
        items.push({
          id: 'toggle',
          label: item.done ? 'Mark not done' : 'Mark done',
          onSelect: () => store.setTaskDone(item.taskId, item.periodKey, !item.done),
        });
      }
      items.push(...openLinks);
    } else {
      const evDone = isEventDone({ questMarks: store.state.questMarks }, step.event);
      items.push(
        {
          id: 'toggle',
          label: evDone ? 'Mark not done' : 'Mark done',
          onSelect: () => store.toggleEventDone(step.event.id),
        },
        {
          id: 'pin',
          label: step.event.pinned ? 'Unpin event' : 'Pin event',
          onSelect: () => togglePinned(step.event),
        },
        {
          id: 'backlog',
          label: 'Open in Backlog',
          onSelect: () => ui.openBacklog({ gameId: game.game.id, preset: 'all', focusRef: eventRef(step.event) }),
        },
        {
          id: 'edit',
          label: 'Edit event',
          onSelect: () => ui.openSheet({ kind: 'event', gameId: game.game.id, eventId: step.event.id }),
        },
        { kind: 'separator', id: 'sep-nav' },
        { id: 'game', label: `Open ${game.game.name}`, onSelect: () => openGame(game.game.id) },
      );
    }
    return { label: what, items };
  });
  return (
    <SwipeRow
      as="li"
      right={swipes.right}
      left={swipes.left}
      ink={game.ink}
      className="today-step"
      data-step={step.key}
      data-kind={step.kind}
      data-done={step.done || undefined}
      data-tone={step.done ? undefined : tone}
      style={{ '--step-ink': game.ink } as CSSProperties}
      {...menu}
    >
      <span className="today-step-logo" aria-hidden>
        <GameLogo game={game.logo} size={compact ? 38 : 44} />
      </span>
      <div className="today-step-main">
        <div className="today-step-head">
          {/* The short name at every width, as the rail and pinboard say it: it always fits beside the capsule. */}
          <span className="today-step-brand" aria-hidden>
            <span className="today-step-brand-name">{game.game.short || game.game.name}</span>
            {game.account && <span className="today-step-brand-account">{game.account}</span>}
          </span>
          <span
            id={whenId}
            className="today-step-when numeral"
            data-tone={tone}
            data-past={(!step.done && left <= 0) || undefined}
          >
            {unmeasured ? (
              // A bar never read has no cap to count down to; it asks for a reading.
              <span className="today-step-when-pill today-step-when-ask">
                <b className="today-step-ask">Enter reading</b>
              </span>
            ) : (
              <>
                {step.kind === 'event' && !step.done && shownEnd(step.at, now, zone, morning) < step.at && (
                  <NightMark at={step.at} tz={zone} />
                )}
                <span className="today-step-when-pill">
                  <b className="today-step-when-left">{step.done ? 'Done' : countdown(left)}</b>
                  <span className="today-step-when-clock">
                    {!step.done && left <= 0 && <span className="sr-only">since </span>}
                    {hhmm(step.at, zone)}
                  </span>
                </span>
              </>
            )}
          </span>
        </div>
        <div className="today-step-body">
          <button
            type="button"
            className="today-step-open"
            aria-describedby={whenId}
            onClick={() => openGame(game.game.id)}
          >
            <span className="today-step-text">
              <span className="today-step-what">{what}</span>{' '}
              <span className="sr-only">
                {game.game.name}
                {game.account ? ` · ${game.account}` : ''}
                {subtitle ? ' · ' : ''}
              </span>
              {subtitle && (
                <span className="today-step-why">
                  <b style={{ color: game.text }}>{subtitle}</b>
                </span>
              )}
            </span>
          </button>
          {step.kind === 'energy' ? (
            // Its own control cell, and on a phone the tray under the row.
            <EnergyControl step={step} game={game.game} ink={game.text} tray={compact} />
          ) : (
            <span className="today-step-ctl">
              {step.kind === 'task' ? (
                <TaskControl step={step} ink={game.ink} what={what} now={now} />
              ) : (
                <EventControl step={step} ink={game.ink} />
              )}
            </span>
          )}
        </div>
        {step.kind === 'event' && !step.done && step.also && step.also.length > 0 && step.also.length <= 4 && (
          <div className="today-step-companions">
            {step.also.map((extra) => (
              <div key={extra.id} className="today-step-body today-step-companion">
                <button
                  type="button"
                  className="today-step-open"
                  onClick={() => useUI.getState().openSheet({ kind: 'eventPeek', eventId: extra.id })}
                >
                  <span className="today-step-text">
                    <span className="today-step-what">{extra.name}</span>
                    <span className="today-step-why">
                      <b style={{ color: game.text }}>
                        ends ·{' '}
                        {shownEnd(extra.end, now, zone, morning) < extra.end && <NightMark at={extra.end} tz={zone} />}
                        {hhmm(extra.end, zone)}
                      </b>
                    </span>
                  </span>
                </button>
                <span className="today-step-ctl">
                  <SingleEventTick event={extra} ink={game.ink} />
                </span>
              </div>
            ))}
          </div>
        )}
      </div>
    </SwipeRow>
  );
}
