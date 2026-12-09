import { memo, useEffect, useRef, useState, type FocusEvent, type ReactNode } from 'react';
import type { EnergyProjection, Resource } from '@memoria/shared';
import { effectiveReserveRegenMinutes, effectiveResourceKind } from '@memoria/shared';
import { clamp, fmtClock, fmtDur, intOr } from '../util';
import { useHoldStep } from '../hold';
import { ProgressBar } from './primitives';
import { Tooltip } from './ui';
import { useScrub } from '../scrub';
import { useApp } from '../store';
import { useUI } from '../ui-store';

/** Names the keys the value field answers; shown on hover. */
export const ENERGY_KEYS_HINT = 'Type a value, or use A (−10), S (−1), D (+1), F (+10)';

const ENERGY_STEP_KEYS: Readonly<Record<string, number>> = {
  a: -10,
  s: -1,
  d: 1,
  f: 10,
};

function StepBtn({ delta, onStep, label }: { delta: number; onStep: (d: number) => void; label: string }) {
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
      data-hold-step=""
      data-holding={hold.holding || undefined}
      onPointerDown={(e) => {
        if (!e.isPrimary || e.button !== 0) return;
        stop();
        const press = { x: e.clientX, y: e.clientY, stepped: false, cancelled: false };
        gesture.current = press;
        if (e.pointerType === 'mouse') {
          e.preventDefault();
          press.stepped = true;
          hold.start(delta);
        } else {
          // Let a scroll cancel the press before any stored value changes.
          pending.current = setTimeout(() => {
            press.stepped = true;
            hold.start(delta);
          }, 350);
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
      className="energy-step energy-row-control flex h-11 w-11 shrink-0 items-center justify-center rounded-ui-full bg-fill-2 text-meta font-bold text-fg-soft ring-1 ring-line-hairline transition hover:bg-fill-3 active:scale-90 fine:h-8 fine:w-8"
      aria-label={`${delta > 0 ? 'Increase' : 'Decrease'} ${label} by ${Math.abs(delta)}`}
    >
      {delta > 0 ? `+${delta}` : delta}
    </button>
  );
}

/**
 * The reading, as a stepper: −, an editable figure against its cap, +.
 *
 * The main value and the reserve are the same instrument pointed at two
 * vessels, so they share one. What they do NOT share is what Enter means: the
 * main field commits the number even when it has not changed, because "it is
 * 60 right now" is a fresh snapshot the projection needs, while the reserve has
 * nothing to timestamp and simply blurs.
 */
export function ValueStepper({
  value,
  cap,
  color,
  label,
  ariaLabel,
  placeholder,
  valueClassName,
  onStep,
  onBeginEdit,
  onDraft,
  onEndEdit,
  onCommit,
  onCommitNext,
  onCancel,
  step = 1,
}: {
  /** The text in the field: the caller's draft, or the live reading. */
  value: string;
  /** How far one press of − or + moves the value. */
  step?: number;
  cap: number;
  color: string;
  /** Names the ± buttons — "Increase Trailblaze Power". */
  label: string;
  ariaLabel: string;
  placeholder?: string;
  valueClassName: string;
  onStep: (delta: number) => void;
  /** Focus: seed the draft from the live reading and arm the edit. */
  onBeginEdit: () => void;
  onDraft: (text: string) => void;
  /** Blur: commit the edit, or discard it. Told where focus went, for a caller with controls of its own. */
  onEndEdit: (event?: FocusEvent<HTMLInputElement>) => void;
  /** Enter. Omitted where the blur that follows already commits. */
  onCommit?: () => void;
  /**
   * Enter in a list of readings: commit, then move to the next field (Shift:
   * the previous) instead of dropping focus to the page.
   */
  onCommitNext?: (reverse: boolean) => void;
  /** Escape: throw the draft away without writing it. */
  onCancel: () => void;
}) {
  const inputRef = useRef<HTMLInputElement>(null);
  return (
    <span className="energy-value-stepper ml-auto flex shrink-0 items-center justify-end gap-1">
      <StepBtn delta={-step} onStep={onStep} label={label} />
      {/* One pill: editable value + "/ cap" together inside the same box. */}
      <Tooltip content={ENERGY_KEYS_HINT}>
        <span
          className="energy-value-box focus-ring-group flex h-11 cursor-text items-center rounded-ui-full bg-fill-2 px-2.5 ring-1 ring-line-hairline transition focus-within:bg-fill-3 fine:h-8"
          onMouseDown={(e) => {
            if (e.target !== inputRef.current) {
              e.preventDefault();
              inputRef.current?.focus();
            }
          }}
        >
          <input
            ref={inputRef}
            // Escape reverts this draft and leaves the field; it never closes the sheet around it.
            data-escape-local=""
            value={value}
            placeholder={placeholder}
            inputMode="numeric"
            enterKeyHint="done"
            onFocus={(e) => {
              onBeginEdit();
              e.target.select();
            }}
            onChange={(e) => onDraft(e.target.value.replace(/[^\d]/g, ''))}
            onBlur={onEndEdit}
            onKeyDown={(e) => {
              const delta = ENERGY_STEP_KEYS[e.key.toLowerCase()];
              if (delta !== undefined && !e.ctrlKey && !e.altKey && !e.metaKey) {
                // Browser repeat already supplies one event per tick; a second
                // timer here would make a held key accelerate unpredictably.
                e.preventDefault();
                onStep(delta);
                return;
              }
              if (e.key === 'Enter') {
                if (onCommitNext) {
                  e.preventDefault();
                  onCommit?.();
                  onCommitNext(e.shiftKey);
                } else {
                  onCommit?.();
                  inputRef.current?.blur();
                }
              }
              if (e.key === 'Escape') {
                onCancel();
                inputRef.current?.blur();
              }
            }}
            className={`energy-value-input min-h-11 bg-transparent text-right fine:min-h-8 tabular-nums outline-none ${valueClassName}`}
            // Room for four digits whatever the value, so every currency on a page lines up.
            style={{ color, width: `${Math.max(4, value.length) + 0.5}ch` }}
            aria-label={ariaLabel}
            aria-description={ENERGY_KEYS_HINT}
            aria-keyshortcuts="a s d f Enter Escape"
          />
          <span className="energy-value-cap inline-block min-w-[6ch] pl-1 text-left text-label tabular-nums text-dim">
            / {cap}
          </span>
        </span>
      </Tooltip>
      <StepBtn delta={step} onStep={onStep} label={label} />
    </span>
  );
}

type BankTone = 'full' | 'max' | 'filling' | 'quiet';

const QUICK_SET =
  'min-h-11 min-w-11 rounded-ui-md px-1.5 text-label font-semibold text-fg-soft underline-offset-4 hover:text-fg hover:underline fine:min-h-6 fine:min-w-0';

/**
 * The bar's second row: what banks its overflow. Same grammar as the bar
 * above it (name, stepper, tube, verdict) one size down, so the two read as a
 * pair and never as two resources.
 */
function BankRow({
  label,
  owner,
  value,
  cap,
  fill,
  color,
  step,
  subtitle,
  tone,
  onStep,
  onBeginEdit,
  onDraft,
  onCancel,
  onEndEdit,
  onCommit,
}: {
  label: string;
  owner: string;
  value: string;
  cap: number;
  fill: number;
  color: string;
  step: number;
  subtitle: string;
  tone: BankTone;
  onStep: (delta: number) => void;
  onBeginEdit: () => void;
  onDraft: (text: string) => void;
  onCancel: () => void;
  onEndEdit: () => void;
  onCommit?: () => void;
}) {
  return (
    <div className="energy-reserve energy-bank" data-reserve>
      <div className="energy-bank-line">
        <span className="energy-bank-name">{label}</span>
        <ValueStepper
          value={value}
          cap={cap}
          color={color}
          label={label}
          ariaLabel={`${label} for ${owner}`}
          placeholder="—"
          valueClassName="text-body font-bold leading-none"
          step={step}
          onStep={onStep}
          onBeginEdit={onBeginEdit}
          onDraft={onDraft}
          onCancel={onCancel}
          onEndEdit={onEndEdit}
          onCommit={onCommit}
        />
      </div>
      <ProgressBar value={fill} color={color} className="energy-bank-tube" />
      {subtitle && (
        <div className="energy-bank-verdict text-meta tabular-nums" data-tone={tone}>
          {subtitle}
        </div>
      )}
    </div>
  );
}

export interface CounterBankProps {
  res: Resource;
  /** null until it has been read. */
  value: number | null;
  onCommit: (value: number) => void;
}

/** A crafted bank (Condensed Resin) under its bar. Enter commits, as the bar's own field does. */
function CounterBank({ res, value, onCommit, owner, color }: CounterBankProps & { owner: string; color: string }) {
  const [draft, setDraft] = useState<string | null>(null);
  const edit = useRef({ dirty: false, cancelled: false });
  const live = useRef(value ?? 0);
  useEffect(() => {
    live.current = value ?? 0;
  }, [value]);
  const commit = (next: number) => {
    onCommit(clamp(Math.round(next), 0, res.cap));
    setDraft(null);
    edit.current.dirty = false;
  };
  const shown = draft ?? (value == null ? '' : String(value));
  const maxed = value != null && value >= res.cap;
  return (
    <BankRow
      label={res.name}
      owner={owner}
      value={shown}
      cap={res.cap}
      fill={value == null || res.cap <= 0 ? 0 : value / res.cap}
      color={color}
      step={1}
      subtitle={value == null ? 'not read yet' : maxed ? 'Max' : ''}
      tone={maxed ? 'max' : 'quiet'}
      onStep={(delta) => commit((draft != null && draft !== '' ? intOr(draft, live.current) : live.current) + delta)}
      onBeginEdit={() => {
        edit.current = { dirty: false, cancelled: false };
        setDraft(value == null ? '' : String(value));
      }}
      onDraft={(text) => {
        edit.current.dirty = true;
        setDraft(text);
      }}
      onCommit={() => commit(intOr(shown, live.current))}
      onCancel={() => {
        edit.current.cancelled = true;
        setDraft(null);
      }}
      onEndEdit={() => {
        const { cancelled, dirty } = edit.current;
        if (!cancelled && dirty && draft != null && draft !== '' && intOr(draft, -1) !== live.current) {
          commit(intOr(draft, live.current));
        } else setDraft(null);
        edit.current = { dirty: false, cancelled: false };
      }}
    />
  );
}

/**
 * Resource row: energy and weekly stock show a bar. Only energy regenerates;
 * weekly stock shows its refill deadline. Counters use compact controls.
 */
export const EnergyRow = memo(function EnergyRow({
  res,
  color,
  reserveColor,
  proj,
  reserve,
  localTz,
  onCommit,
  note,
  need,
  pulse,
  onTouched,
  counter,
  onCommitNext,
}: {
  res: Resource;
  color: string;
  reserveColor?: string;
  proj: EnergyProjection;
  reserve?: number;
  /** Not read here: a new minute re-renders the row, so its clocks stay current. */
  now: number;
  localTz: string;
  onCommit: (value: number, reserve?: number) => void;
  /** Small text at the end of the status line, only when the reading needs a look. */
  note?: ReactNode;
  /** In a running game's session, the part of this row to bring forward. */
  need?: 'value' | 'reserve';
  /** A minute into the session and still owed: the part pulses. */
  pulse?: boolean;
  /** The player entered or confirmed a part of the reading. */
  onTouched?: (part: 'value' | 'reserve') => void;
  /** A counter crafted from this bar (Condensed Resin), shown as the bar's second row. */
  counter?: CounterBankProps;
  /** Enter in the value: commit, then move on (Shift: back) instead of dropping focus. */
  onCommitNext?: (reverse: boolean) => void;
}) {
  const kind = effectiveResourceKind(res);
  const compact = kind === 'counter';
  const spentAllRef = useRef<HTMLButtonElement>(null);
  // The pulse only runs while the row is on screen; offscreen it would burn frames for nobody.
  const rowRef = useRef<HTMLDivElement>(null);
  const pulsing = Boolean(need && pulse);
  const [onScreen, setOnScreen] = useState(true);
  useEffect(() => {
    const node = rowRef.current;
    if (!pulsing || !node || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver(([entry]) => setOnScreen(entry?.isIntersecting ?? true));
    observer.observe(node);
    return () => {
      observer.disconnect();
      setOnScreen(true);
    };
  }, [pulsing]);
  const [draft, setDraft] = useState<string | null>(null);
  const [reserveDraft, setReserveDraft] = useState<string | null>(null);
  const liveRef = useRef({ value: proj.value, reserve: reserve ?? 0 });
  // Commit on blur only after a real edit (dirty) that wasn't cancelled with
  // Escape; otherwise focusing a row while the projection ticks would commit
  // the stale displayed value and roll back regenerated energy.
  const mainEdit = useRef({ dirty: false, cancelled: false });
  const reserveEdit = useRef({ dirty: false, cancelled: false });

  useEffect(() => {
    liveRef.current = { value: proj.value, reserve: reserve ?? 0 };
  }, [proj.value, reserve]);

  const liveValue = proj.hasSnapshot ? proj.value : null;
  const shown = draft ?? (liveValue == null ? '' : String(liveValue));

  const commit = (value: number, nextReserve = liveRef.current.reserve) => {
    const clamped = Math.min(res.cap, Math.max(0, Math.round(value)));
    onCommit(clamped, res.reserveCap > 0 ? nextReserve : undefined);
    onTouched?.('value');
    setDraft(null);
    mainEdit.current.dirty = false;
  };

  // A one-tap reading throws away the old one; the toast brings it back.
  const commitWithUndo = (value: number, text: string) => {
    const before = useApp.getState().history.journal.at(-1)?.id;
    commit(value);
    const id = useApp.getState().history.journal.at(-1)?.id;
    if (id && id !== before) useUI.getState().showUndo(text, () => useApp.getState().undoActivity(id));
  };

  const step = (d: number) => {
    const base =
      draft != null && draft !== ''
        ? intOr(draft, liveRef.current.value)
        : proj.hasSnapshot
          ? liveRef.current.value
          : 0;
    commit(base + d);
  };

  const reserveStep = (d: number) => {
    const base =
      reserveDraft != null && reserveDraft !== ''
        ? intOr(reserveDraft, liveRef.current.reserve)
        : liveRef.current.reserve;
    onCommit(liveRef.current.value, clamp(base + d, 0, res.reserveCap));
    onTouched?.('reserve');
    setReserveDraft(null);
    reserveEdit.current.dirty = false;
  };

  // Dragging along the bar sets the reading: the pill shows it live, letting go commits.
  const [scrubbed, setScrubbed] = useState<number | null>(null);
  const scrub = useScrub({
    cap: res.cap,
    value: proj.hasSnapshot ? proj.value : 0,
    mode: 'absolute',
    measure: (zone) => zone.querySelector<HTMLElement>('.meter') ?? zone,
    onDraft: (value) => {
      setScrubbed(value);
      setDraft(String(value));
    },
    onCommit: (value) => {
      setScrubbed(null);
      commit(value);
    },
    onCancel: () => {
      setScrubbed(null);
      setDraft(null);
    },
  });

  const pct = res.cap > 0 ? Math.min(100, ((scrubbed ?? proj.precise) / res.cap) * 100) : 0;
  const reserveValue = reserve ?? 0;
  const reservePct = res.reserveCap > 0 ? Math.min(100, (reserveValue / res.reserveCap) * 100) : 0;
  const reserveAccent = reserveColor ?? color;
  const reserveLabel = res.reserveLabel ?? 'Reserve';
  // Opt-in, and only opt-in. The reserve used to unfold itself the moment the
  // bar capped or the overflow was non-zero, which is most of the time for the
  // games that have one — so the card silently grew a second stepper, a second
  // tube and a second subtitle that nobody asked for. The summary line below
  // carries the whole reading; opening it is the user's decision and it sticks.
  // Urgency is TIME based, not %: red when capping within 2h (or already full),
  // amber within 8h, green otherwise.
  const urgency =
    !compact && kind === 'regen' && proj.hasSnapshot && res.regenMinutes > 0
      ? proj.isFull || (proj.msToFull != null && proj.msToFull < 2 * 3_600_000)
        ? 'danger'
        : proj.msToFull != null && proj.msToFull < 8 * 3_600_000
          ? 'warn'
          : 'ok'
      : null;

  let subtitle = '';
  if (compact || kind === 'weekly') {
    if (kind === 'weekly' && proj.weeklyResetAt != null) {
      subtitle = `refills ${fmtClock(proj.weeklyResetAt, localTz)}`;
      if (!proj.hasSnapshot) subtitle += ' · not read yet';
    } else if (!proj.hasSnapshot) subtitle = 'not read yet';
    // The bar says how much more fits; words only when it is maxed.
    else if (compact && res.cap > 0 && proj.value >= res.cap) subtitle = 'Max';
  } else if (!proj.hasSnapshot) subtitle = 'not read yet';
  else if (proj.isFull && res.reserveCap > 0) subtitle = 'Full';
  else if (proj.isFull) subtitle = `Full${proj.overflow > 0 ? ` · ${proj.overflow} wasted` : ''}`;
  else if (proj.fullAt != null && proj.msToFull != null)
    subtitle = `full ${fmtClock(proj.fullAt, localTz)} · ${fmtDur(proj.msToFull)}`;

  let reserveSubtitle = '';
  if (res.reserveCap > 0) {
    if (reserveValue >= res.reserveCap) reserveSubtitle = 'Full';
    else if (proj.isFull && proj.reserveFullAt != null) {
      const reserveRegenMinutes = effectiveReserveRegenMinutes(res);
      const reserveFullAt = proj.reserveFullAt;
      reserveSubtitle = `+1 / ${reserveRegenMinutes}m · full ${fmtClock(reserveFullAt, localTz)}`;
    }
  }

  return (
    <div
      ref={rowRef}
      className="group/row"
      data-energy-row
      data-need={need}
      data-pulse={(pulsing && onScreen) || undefined}
    >
      {/* Name and stepper share one line; a long name wraps rather than pushing the stepper down. */}
      <div className="energy-row-line flex items-center gap-x-2 gap-y-1.5">
        <span className="flex min-w-0 flex-1 items-center">
          <span className="energy-resource-name line-clamp-2 text-title font-semibold leading-tight text-fg-soft [overflow-wrap:anywhere]">
            {res.name}
          </span>
        </span>

        <ValueStepper
          value={shown}
          cap={res.cap}
          color={color}
          label={res.name}
          ariaLabel={`${res.name} current value`}
          placeholder="—"
          // The readout is the content. It used to sit at text-body, the same
          // size as every task name on the card, which left the number the user
          // opened the app to read tied for smallest-thing-on-screen. Title size
          // makes it the clear second voice after the game's own name.
          // leading-none keeps it inside the 28px pill.
          valueClassName="text-title font-black leading-none"
          onStep={step}
          onBeginEdit={() => {
            mainEdit.current = { dirty: false, cancelled: false };
            setDraft(liveValue == null ? '' : String(liveValue));
          }}
          onDraft={(text) => {
            mainEdit.current.dirty = true;
            setDraft(text);
          }}
          onCommit={() => commit(intOr(shown, liveValue ?? 0))}
          onCommitNext={onCommitNext}
          onCancel={() => {
            mainEdit.current.cancelled = true;
            setDraft(null);
          }}
          onEndEdit={() => {
            const edit = mainEdit.current;
            if (
              !edit.cancelled &&
              edit.dirty &&
              draft != null &&
              draft !== '' &&
              intOr(draft, -1) !== liveRef.current.value
            ) {
              commit(intOr(draft, liveValue ?? 0));
            } else setDraft(null);
            mainEdit.current = { dirty: false, cancelled: false };
          }}
        />
      </div>

      {!compact && (
        <>
          <div className="energy-scrub" {...scrub}>
            <ProgressBar value={pct / 100} color={color} />
          </div>

          {/* The resource's own verdict, directly under its own tube. It used to
              be printed after the whole reserve block, so an open reserve read
              "fills while Trailblaze Power is capped / full Sat 10:10" — two
              lines about two different vessels, stacked as if they were one. */}
          <div className="mt-1 flex flex-wrap items-baseline gap-x-3">
            <span
              className={`min-w-0 text-meta tabular-nums ${
                proj.isFull && urgency === 'danger'
                  ? 'font-bold text-danger-fg'
                  : urgency === 'danger'
                    ? 'text-danger-fg'
                    : urgency === 'warn'
                      ? 'text-warn-fg'
                      : urgency === 'ok'
                        ? 'text-ok-fg'
                        : 'text-fg-soft'
              }`}
            >
              {subtitle}
            </span>
            {/* Value chips: they state the reading. Where a reading comes from (Refresh, Snip)
                lives in the card's heading, and its age at the end of this line. */}
            {kind === 'regen' && (
              <span
                className="energy-quick-set -my-3 inline-flex items-center gap-1 sm:my-0"
                role="group"
                aria-label={`Set ${res.name}`}
              >
                <button
                  ref={spentAllRef}
                  type="button"
                  className={QUICK_SET}
                  aria-label={`Spent all ${res.name}`}
                  onClick={() => commitWithUndo(0, `${res.name} set to 0`)}
                >
                  Spent all
                </button>
                {/* Kept in place while full, only hidden, so the line never reflows under the pointer. */}
                <button
                  type="button"
                  className={`${QUICK_SET} min-w-max transition-[opacity,visibility] duration-(--dur-1) ease-(--ease-move) ${
                    proj.isFull ? 'pointer-events-none invisible opacity-0' : 'visible opacity-100'
                  }`}
                  aria-label={`${res.name} full`}
                  aria-hidden={proj.isFull || undefined}
                  tabIndex={proj.isFull ? -1 : undefined}
                  onClick={(event) => {
                    // The chip hides once the bar is full, so focus moves on to its neighbour first.
                    if (document.activeElement === event.currentTarget)
                      spentAllRef.current?.focus({ preventScroll: true });
                    commitWithUndo(res.cap, `${res.name} set to full`);
                  }}
                >
                  Full
                </button>
              </span>
            )}
            {note && (
              <span data-reading-status className="ml-auto text-label tabular-nums text-muted">
                {note}
              </span>
            )}
          </div>

          {res.reserveCap > 0 && (
            <BankRow
              label={reserveLabel}
              owner={res.name}
              value={reserveDraft ?? String(reserveValue)}
              cap={res.reserveCap}
              fill={reservePct / 100}
              color={reserveAccent}
              // A 2,400 reserve moved by 1 is not a control; large ones move by 10.
              step={res.reserveCap >= 200 ? 10 : 1}
              subtitle={reserveSubtitle}
              tone={reserveValue >= res.reserveCap ? 'full' : proj.isFull ? 'filling' : 'quiet'}
              onStep={reserveStep}
              onBeginEdit={() => {
                reserveEdit.current = { dirty: false, cancelled: false };
                setReserveDraft(String(reserveValue));
              }}
              onDraft={(text) => {
                reserveEdit.current.dirty = true;
                setReserveDraft(text);
              }}
              onCancel={() => {
                reserveEdit.current.cancelled = true;
                setReserveDraft(null);
              }}
              onEndEdit={() => {
                const edit = reserveEdit.current;
                if (!edit.cancelled && edit.dirty && reserveDraft != null && reserveDraft !== '') {
                  const next = clamp(intOr(reserveDraft, reserveValue), 0, res.reserveCap);
                  if (next !== liveRef.current.reserve) onCommit(liveRef.current.value, next);
                }
                // Looking at the reserve and leaving it as it is confirms it.
                if (!edit.cancelled) onTouched?.('reserve');
                setReserveDraft(null);
                reserveEdit.current = { dirty: false, cancelled: false };
              }}
            />
          )}
          {res.reserveCap <= 0 && counter && <CounterBank owner={res.name} color={reserveAccent} {...counter} />}
        </>
      )}

      {compact && (
        <>
          {/* A stock you bank, like Condensed Resin: the bar answers "is it maxed?". */}
          {res.cap > 0 && proj.hasSnapshot && <ProgressBar value={pct / 100} color={color} />}
          {subtitle && (
            <div
              className={`mt-1 text-meta tabular-nums ${
                proj.hasSnapshot && proj.value >= res.cap ? 'font-bold text-warn-fg' : 'text-fg-soft'
              }`}
            >
              {subtitle}
            </div>
          )}
        </>
      )}
    </div>
  );
});
