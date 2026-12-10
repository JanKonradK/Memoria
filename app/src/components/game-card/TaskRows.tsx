import { useState } from 'react';
import type { ChecklistItem } from '@memoria/shared';
import { haptic } from '../../hooks';
import { fmtDur } from '../../util';
import { SwipeRow, type SwipeAction } from '../../swipe-row';
import { Tick } from '../primitives';
import { Tooltip } from '../ui';
import { CheckInFailureNote, useCheckInClaim } from '../CheckInClaim';
import { CompletionTick, DEADLINE_TONE, deadlineUrgency, runWithUndo, type GameControlActions } from './shared';

/** Shared geometry for every task row, so the three modes read as one list. */
const TASK_ROW =
  'game-task-row group flex min-h-11 w-full items-center gap-2 rounded-ui-md px-1.5 py-1 text-left transition duration-(--dur-fast) hover:bg-fill-2 fine:min-h-8';
/** The same row as a plain label, for a task whose tick is its own button. */
const TASK_LABEL = 'game-task-row flex min-h-11 w-full items-center gap-2 px-1.5 py-1 text-left fine:min-h-8';
const LINKED_ACTION_BTN =
  'min-h-11 shrink-0 rounded-ui-sm px-2 text-caption font-semibold hover:bg-fill-2 fine:min-h-8';

type TaskTone = 'done' | 'waiting' | 'idle' | 'warn' | 'danger';

const TASK_TONE: Record<Exclude<TaskTone, 'idle'>, string> = {
  done: 'text-dim',
  waiting: 'text-dim',
  danger: 'font-bold text-danger-fg',
  warn: 'text-warn-fg',
};

/**
 * A task name: outer span owns truncation, inner span shrink-wraps words so
 * the strike-through animates to the exact text width.
 */
function TaskName({ children, tone, core }: { children: string; tone: TaskTone; core: boolean }) {
  const ink = tone === 'idle' ? (core ? 'font-bold text-fg' : 'text-fg-soft') : TASK_TONE[tone];
  return (
    <span data-task-name className={`min-w-0 flex-1 text-body transition duration-(--dur-fast) md:truncate ${ink}`}>
      <span className="task-strike" data-done={tone === 'done'}>
        {children}
      </span>
    </span>
  );
}

/** A dispatch task (expeditions, assignments, etc.): tick tracks period completion, meta tracks return time. */
function TimerTaskRow({
  item,
  color,
  now,
  onRestart,
  onAdvance,
}: {
  item: ChecklistItem;
  color: string;
  now: number;
  onRestart: () => void;
  onAdvance: () => void;
}) {
  const left = item.timerEndsAt != null ? item.timerEndsAt - now : 0;
  const durationMs = item.timerDurationMinutes * 60_000;
  const running = item.timerRunning;
  const waitingToCollect = item.timerReady && !item.done;
  const stepped = running && item.timerStepMinutes != null;
  const stepLabel =
    item.timerStepMinutes != null && item.timerStepMinutes % 60 === 0
      ? `${item.timerStepMinutes / 60} hours`
      : `${item.timerStepMinutes} minutes`;
  const fraction = running && durationMs > 0 ? Math.min(1, Math.max(0, 1 - left / durationMs)) : 0;
  const tone: TaskTone = item.done ? 'done' : running ? 'waiting' : 'idle';
  const action = stepped
    ? `subtract ${stepLabel} from the timer`
    : waitingToCollect
      ? 'collect and resend'
      : item.done
        ? 'collected — resend again now'
        : 'mark collected and resent';

  return (
    <button
      type="button"
      onClick={stepped ? onAdvance : onRestart}
      className={TASK_ROW}
      aria-label={`${item.name}: ${action}`}
      aria-pressed={item.done}
    >
      <TaskName tone={tone} core={item.core}>
        {item.name}
      </TaskName>
      {waitingToCollect ? (
        <span className={`shrink-0 text-meta font-bold ${item.cadence === 'custom' ? 'text-danger-fg' : 'text-ok-fg'}`}>
          {item.cadence === 'custom' ? 'Ready' : 'Collect'}
        </span>
      ) : running ? (
        <Tooltip content="When this dispatch returns">
          <span className="shrink-0 text-meta tabular-nums text-dim">back {fmtDur(left)}</span>
        </Tooltip>
      ) : null}
      {!item.done && running ? (
        <Tick fraction={fraction} color={color} />
      ) : (
        <CompletionTick done={item.done} color={color} danger={waitingToCollect && item.cadence === 'custom'} />
      )}
    </button>
  );
}

/** Multi-step task with a segmented pie tick; clicking the full circle resets it. */
function CountTaskRow({ item, color, onAdvance }: { item: ChecklistItem; color: string; onAdvance: () => void }) {
  return (
    <button
      type="button"
      onClick={onAdvance}
      className={TASK_ROW}
      aria-label={`${item.name}: ${item.countDone} of ${item.countTarget} done${item.done ? ', complete — click to reset' : ', click to mark one more'}`}
    >
      <TaskName tone={item.done ? 'done' : 'idle'} core={item.core}>
        {item.name}
      </TaskName>
      {!item.done && item.countDone > 0 && (
        <span className="shrink-0 text-caption font-bold tabular-nums text-muted">
          {item.countDone}/{item.countTarget}
        </span>
      )}
      <CompletionTick done={item.done} segments={{ current: item.countDone, total: item.countTarget }} color={color} />
    </button>
  );
}

function TaskRow({
  item,
  color,
  now,
  showDeadline,
  showTick = true,
  onToggle,
}: {
  item: ChecklistItem;
  color: string;
  now: number;
  showDeadline: boolean;
  showTick?: boolean;
  onToggle?: () => void;
}) {
  const left = item.resetAt - now;
  const urgency = deadlineUrgency(left, item.done);
  const content = (
    <>
      <TaskName tone={item.done ? 'done' : urgency} core={item.core}>
        {item.name}
      </TaskName>
      {showDeadline && !item.done && (
        <span className={`shrink-0 text-caption tabular-nums ${DEADLINE_TONE[urgency]}`}>{fmtDur(left)}</span>
      )}
      {showTick && <CompletionTick done={item.done} color={color} />}
    </>
  );
  if (!onToggle) return <span className={TASK_LABEL}>{content}</span>;
  return (
    <button
      type="button"
      onClick={() => {
        haptic();
        onToggle();
      }}
      // Deliberately no aria-label so the urgency countdown stays in the accessible name.
      aria-pressed={item.done}
      className={TASK_ROW}
    >
      {content}
    </button>
  );
}

/** External-site task (e.g. HoYoLAB check-in) with inline claim or open-then-mark-done flow. */
function LinkedTaskRow({
  item,
  color,
  now,
  showDeadline,
  actions,
}: {
  item: ChecklistItem;
  color: string;
  now: number;
  showDeadline: boolean;
  actions: GameControlActions;
}) {
  const [opened, setOpened] = useState(false);
  const checkIn = useCheckInClaim(item, actions.setTaskDone);
  const done = () => {
    actions.setTaskDone(item.taskId, item.periodKey, true);
    setOpened(false);
  };
  const toggle = () => {
    haptic();
    actions.setTaskDone(item.taskId, item.periodKey, !item.done);
  };
  return (
    <div className="flex flex-wrap items-center gap-1">
      <div className="min-w-0 flex-1">
        <TaskRow item={item} color={color} now={now} showDeadline={showDeadline} showTick={false} />
      </div>
      {!item.done && checkIn.available && (
        <button
          type="button"
          className={`${LINKED_ACTION_BTN} text-accent-fg disabled:opacity-60`}
          aria-label={checkIn.busy ? `Claiming ${item.name}` : `Claim ${item.name}`}
          aria-busy={checkIn.busy}
          disabled={checkIn.busy}
          onClick={checkIn.claim}
        >
          {checkIn.busy ? 'Claiming…' : checkIn.failure ? 'Retry' : 'Claim'}
        </button>
      )}
      {!item.done &&
        (!checkIn.available || checkIn.failure) &&
        (opened ? (
          <button type="button" className={`${LINKED_ACTION_BTN} text-fg`} onClick={done}>
            Mark done
          </button>
        ) : (
          <Tooltip content={`Open ${item.name}`}>
            <a
              href={item.link}
              target="_blank"
              rel="noreferrer"
              className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-ui-sm text-accent-fg hover:bg-fill-2 fine:min-h-8 fine:min-w-8"
              aria-label={`Open ${item.name}`}
              onClick={() => setOpened(true)}
            >
              <svg viewBox="0 0 20 20" aria-hidden className="icon h-4 w-4" fill="none" stroke="currentColor">
                <path
                  d="M11 4h5v5M16 4l-7 7M14 11.5V15a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1h3.5"
                  strokeLinecap="round"
                  strokeLinejoin="round"
                />
              </svg>
            </a>
          </Tooltip>
        ))}
      {/* Keep the tick flush to the right edge so every row's tick aligns in one column. */}
      <button
        type="button"
        aria-label={item.done ? `Reopen ${item.name}` : `Mark ${item.name} done`}
        aria-pressed={item.done}
        onClick={toggle}
        className="inline-flex min-h-11 shrink-0 items-center justify-center rounded-ui-md px-1.5 transition hover:bg-fill-2 fine:min-h-8"
      >
        <CompletionTick done={item.done} color={color} />
      </button>
      {checkIn.failure && !item.done && <CheckInFailureNote failure={checkIn.failure} className="basis-full pl-1" />}
    </div>
  );
}

export function TaskControl({
  item,
  now,
  actions,
  color,
  showDeadline = true,
}: {
  item: ChecklistItem;
  now: number;
  actions: GameControlActions;
  color: string;
  showDeadline?: boolean;
}) {
  let right: SwipeAction | null;
  let left: SwipeAction | null;
  let row;

  if (item.mode === 'timer') {
    const stepped = item.timerRunning && item.timerStepMinutes != null;
    const restartTimer = () =>
      runWithUndo(item.done ? `${item.name} restarted` : `${item.name} timer started`, () =>
        actions.restartTaskTimer(item.taskId, item.periodKey),
      );
    const advanceTimer = () => actions.advanceTaskTimer(item.taskId, item.periodKey, item.timerStepMinutes ?? 0);
    right = stepped
      ? { label: 'Sooner', run: advanceTimer }
      : { label: item.done ? 'Resend' : 'Collect', run: restartTimer };
    left = null;
    row = <TimerTaskRow item={item} color={color} now={now} onRestart={restartTimer} onAdvance={advanceTimer} />;
  } else if (item.mode === 'count') {
    const incrementCount = () =>
      actions.setTaskCount(item.taskId, item.periodKey, Math.min(item.countTarget, item.countDone + 1));
    right = item.done ? null : { label: '+1', run: incrementCount };
    left =
      item.countDone > 0
        ? {
            label: '−1',
            run: () => actions.setTaskCount(item.taskId, item.periodKey, Math.max(0, item.countDone - 1)),
          }
        : null;
    row = (
      <CountTaskRow
        item={item}
        color={color}
        onAdvance={() => {
          if (item.done) {
            runWithUndo(`${item.name} reset`, () => actions.setTaskCount(item.taskId, item.periodKey, 0));
          } else {
            incrementCount();
          }
        }}
      />
    );
  } else {
    right = item.done ? null : { label: 'Done', run: () => actions.setTaskDone(item.taskId, item.periodKey, true) };
    left = item.done ? { label: 'Not done', run: () => actions.setTaskDone(item.taskId, item.periodKey, false) } : null;
    row = item.link ? (
      <LinkedTaskRow item={item} color={color} now={now} showDeadline={showDeadline} actions={actions} />
    ) : (
      <TaskRow
        item={item}
        color={color}
        now={now}
        showDeadline={showDeadline}
        onToggle={() => actions.setTaskDone(item.taskId, item.periodKey, !item.done)}
      />
    );
  }

  return (
    <SwipeRow right={right} left={left} ink={color} className="look-row game-task-swipe">
      {row}
    </SwipeRow>
  );
}
