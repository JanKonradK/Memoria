import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import type { AppState, ChecklistItem, Game } from '@memoria/shared';
import { resolveGameLayout } from '@memoria/shared';
import { useApp, type AppStore } from '../../store';
import { useUI } from '../../ui-store';
import { useReducedMotion } from '../../hooks';
import { Tick } from '../primitives';

export const CADENCE_ORDER = ['daily', 'custom', 'weekly', 'monthly'] as const;
export const CADENCE_LABEL = { daily: 'Daily', custom: 'Cycle', weekly: 'Weekly', monthly: 'Monthly' } as const;

/** Undone tasks escalate as their reset approaches: amber < 2h, pulsing red < 20 min. */
export const TASK_DANGER_MS = 20 * 60_000;
export const TASK_WARN_MS = 120 * 60_000;

/** Duration of the completion burst in index.css, plus headroom for the fallback. */
const SWEEP_TIMEOUT_MS = 1200;

export type GameControlActions = Pick<
  AppStore,
  'setTaskDone' | 'restartTaskTimer' | 'advanceTaskTimer' | 'setTaskCount' | 'setEnergy' | 'adjustEnergy'
>;

export type DeadlineUrgency = 'idle' | 'warn' | 'danger';

export const DEADLINE_TONE: Record<DeadlineUrgency, string> = {
  idle: 'text-dim',
  warn: 'text-warn-fg',
  danger: 'font-bold text-danger-fg',
};

export function deadlineUrgency(left: number | null, inactive: boolean): DeadlineUrgency {
  if (inactive || left == null) return 'idle';
  if (left < TASK_DANGER_MS) return 'danger';
  if (left < TASK_WARN_MS) return 'warn';
  return 'idle';
}

/** Rows a player hid in the retired layout editor, or from Game settings: `resource:<id>`, `task:<id>`, `quick-spend`, `events`. */
export function hiddenRows(game: Game, state: AppState): ReadonlySet<string> {
  return new Set(
    game.cardLayout
      ? resolveGameLayout(game, state.resources, state.tasks)
          .filter((item) => item.hidden)
          .map((item) => item.id)
      : [],
  );
}

/**
 * The checklist split into its cadences, in the order a day is actually
 * worked: dailies, then open cycles, then weekly and monthly. Core tasks lead.
 */
export function groupChecklist(checklist: ChecklistItem[]): Array<{
  cadence: ChecklistItem['cadence'];
  items: ChecklistItem[];
  done: number;
  /** The one deadline the whole group shares — null when its members differ. */
  resetAt: number | null;
}> {
  return CADENCE_ORDER.map((cadence) => {
    const items = checklist
      .filter((item) => item.cadence === cadence)
      .sort((a, b) => Number(b.core) - Number(a.core) || a.sort - b.sort || a.name.localeCompare(b.name));
    const shared = items.every((item) => item.resetAt === items[0]?.resetAt);
    return {
      cadence,
      items,
      done: items.filter((item) => item.done).length,
      resetAt: shared && items[0] ? items[0].resetAt : null,
    };
  }).filter((group) => group.items.length > 0);
}

/** Records a reversible task reset or timer restart under an Undo toast. */
export function runWithUndo(label: string, run: () => void): void {
  const before = useApp.getState?.()?.history?.journal?.at(-1)?.id;
  run();
  const actionId = useApp.getState?.()?.history?.journal?.at(-1)?.id;
  if (actionId && actionId !== before) {
    useUI.getState().showUndo(label, () => useApp.getState().undoActivity(actionId));
  }
}

/** The rule that opens a band of the card: a name, a hairline, and its summary. */
export function BandRule({ label, children }: { label: string; children?: ReactNode }) {
  return (
    <div className="look-rule mt-3 flex items-center gap-2 first:mt-0">
      <span className="look-rule-label shrink-0 text-meta font-semibold text-muted">{label}</span>
      <span aria-hidden className="look-rule-line h-px min-w-4 flex-1 bg-line-hairline" />
      {children}
    </div>
  );
}

/** One completion burst when `done` flips true; skipped when reduced motion is preferred. */
function useCompletionSweep(done: boolean): {
  sweep: boolean;
  checkEnter: 'burst' | 'pop' | 'none';
  end: () => void;
} {
  const reduced = useReducedMotion();
  const [sweep, setSweep] = useState(false);
  const [burst, setBurst] = useState(false);
  const prev = useRef(done);

  useEffect(() => {
    if (done && !prev.current && !reduced) {
      setSweep(true);
      setBurst(true);
    }
    if (!done) {
      setSweep(false);
      setBurst(false);
    }
    prev.current = done;
  }, [done, reduced]);

  // Fallback timer in case `animationend` never fires in a background tab.
  useEffect(() => {
    if (!sweep) return undefined;
    const timer = setTimeout(() => setSweep(false), SWEEP_TIMEOUT_MS);
    return () => clearTimeout(timer);
  }, [sweep]);

  return {
    sweep,
    checkEnter: sweep ? 'burst' : burst ? 'none' : 'pop',
    end: useCallback(() => setSweep(false), []),
  };
}

/** Circular tick box with completion burst; supports optional pie segments. */
export function CompletionTick({
  done,
  color,
  danger = false,
  segments,
  className,
}: {
  done: boolean;
  color: string;
  danger?: boolean;
  segments?: { current: number; total: number };
  className?: string;
}) {
  const { sweep, checkEnter, end } = useCompletionSweep(done);
  return (
    <Tick
      checked={done}
      segments={segments}
      color={color}
      danger={danger}
      sweep={sweep}
      checkEnter={checkEnter}
      onSweepEnd={end}
      className={className}
    />
  );
}

/** An event's tick: a plain circle for one part, a ring of sectors that fill as its parts are ticked. */
export function EventTick({
  ticked,
  total,
  color,
  className,
}: {
  ticked: number;
  total: number;
  color: string;
  className?: string;
}) {
  return (
    <CompletionTick
      done={ticked >= total}
      segments={total > 1 && ticked > 0 && ticked < total ? { current: ticked, total } : undefined}
      color={color}
      className={className}
    />
  );
}
