import { useState, type ReactNode } from 'react';
import type { ChecklistItem, Game } from '@memoria/shared';
import { isTickableDaily } from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { gameInk, gameTitleInk } from '../../game-color';
import { useGround } from '../../theme';
import { fmtDur } from '../../util';
import { passSession } from '../../session-focus';
import { Tooltip } from '../ui';
import {
  BandRule,
  CADENCE_LABEL,
  DEADLINE_TONE,
  deadlineUrgency,
  groupChecklist,
  type GameControlActions,
} from './shared';
import { TaskControl } from './TaskRows';

const RULE_ACTION_BTN =
  '-my-2.5 inline-flex min-h-11 shrink-0 items-center rounded-ui-sm px-2 py-1.5 text-caption font-semibold hover:bg-fill-2 focus-visible:bg-fill-2 fine:-my-1.5 fine:min-h-0';

function ChecklistGroupRule({
  cadence,
  done,
  total,
  resetAt,
  now,
  action,
}: {
  cadence: ChecklistItem['cadence'];
  done: number;
  total: number;
  resetAt: number | null;
  now: number;
  action?: ReactNode;
}) {
  const left = resetAt == null ? null : resetAt - now;
  const complete = done >= total;
  const tone = DEADLINE_TONE[deadlineUrgency(left, complete)];
  return (
    <BandRule label={CADENCE_LABEL[cadence]}>
      <span className={`shrink-0 text-caption font-bold tabular-nums ${complete ? 'text-ok-fg' : 'text-dim'}`}>
        {done}/{total}
      </span>
      {left != null && (
        <Tooltip content={`${CADENCE_LABEL[cadence]} reset`}>
          <span className={`shrink-0 text-caption tabular-nums ${tone}`}>{fmtDur(left)}</span>
        </Tooltip>
      )}
      {action}
    </BandRule>
  );
}

export function ChecklistControls({
  game,
  checklist,
  now,
  actions,
}: {
  game: Game;
  checklist: ChecklistItem[];
  now: number;
  actions: GameControlActions;
}) {
  const ground = useGround();
  const tickColor = gameInk(game, ground);
  const actionInk = gameTitleInk(game, ground, 4.5);
  const completeDailies = useApp((store) => store.completeDailies);
  const undoActivity = useApp((store) => store.undoActivity);
  const history = useApp((store) => store.history);
  const [completedAction, setCompletedAction] = useState<string>();
  const canComplete = checklist.some(isTickableDaily);
  const canUndo = completedAction && history.journal.some((entry) => entry.id === completedAction && !entry.undone);

  if (game.paused || checklist.length === 0) return null;
  const groups = groupChecklist(checklist);

  const dailyAction = canUndo ? (
    <button
      type="button"
      className={RULE_ACTION_BTN}
      style={{ color: actionInk }}
      aria-label={`Undo completing dailies for ${game.name}`}
      onClick={() => {
        undoActivity(completedAction);
        setCompletedAction(undefined);
        useUI.getState().dismissUndo();
      }}
    >
      Undo
    </button>
  ) : canComplete ? (
    <Tooltip content="Tick all dailies">
      <button
        type="button"
        className={`${RULE_ACTION_BTN} gap-1`}
        style={{ color: actionInk }}
        aria-label={`Tick all dailies for ${game.name}`}
        onClick={() => {
          passSession(game.id, 'energy', 'reserve');
          const actionId = completeDailies(game.id);
          setCompletedAction(actionId);
          if (actionId) {
            useUI.getState().showUndo(`${game.name} dailies ticked`, () => {
              undoActivity(actionId);
              setCompletedAction(undefined);
            });
          }
        }}
      >
        <svg viewBox="0 0 20 20" aria-hidden className="icon h-4 w-4" fill="none" stroke="currentColor">
          <path d="m2.5 10.5 3 3 6.5-7M9.5 13l.5.5 6.5-7" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
        <span aria-hidden>Tick all</span>
      </button>
    </Tooltip>
  ) : undefined;

  return (
    <div data-section="tasks" className="mt-3.5">
      {groups.map((group) => (
        <section
          key={group.cadence}
          data-cadence={group.cadence}
          className="mt-3 first:mt-0"
          aria-label={`${CADENCE_LABEL[group.cadence]} tasks for ${game.name}`}
        >
          <ChecklistGroupRule
            cadence={group.cadence}
            done={group.done}
            total={group.items.length}
            resetAt={group.resetAt}
            now={now}
            action={group.cadence === 'daily' ? dailyAction : undefined}
          />
          <div className="mt-0.5 space-y-0.5">
            {group.items.map((item) => (
              <TaskControl
                key={`${item.taskId}|${item.periodKey}`}
                item={item}
                now={now}
                actions={actions}
                color={tickColor}
                showDeadline={group.resetAt == null}
              />
            ))}
          </div>
        </section>
      ))}
    </div>
  );
}
