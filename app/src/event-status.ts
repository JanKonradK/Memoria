import { eventMark, eventStatus, type AppState, type GameEvent } from '@memoria/shared';
import { withUndo } from './codes';
import { useApp } from './store';

type EventsAndMarks = Pick<AppState, 'events' | 'questMarks'>;

/** Whether an event is done, by its mark when it has one (`eventStatus`), else by its row. */
export function isEventDone(state: Pick<AppState, 'questMarks'>, event: GameEvent): boolean {
  return eventStatus(state, event) === 'done';
}

const resolved = new WeakMap<GameEvent[], { marks: AppState['questMarks']; events: GameEvent[] }>();

/**
 * The events as every screen reads them: an event's `done` and `partsDone`
 * follow `eventStatus`, so a mark (`ev:<sourceKey>`, `ev:id:<id>`) outranks
 * the row's own fields once one exists. Without any event mark this is the
 * stored array itself, so nothing downstream sees a new reference.
 */
export function resolveEvents(state: EventsAndMarks): GameEvent[] {
  const cached = resolved.get(state.events);
  if (cached && cached.marks === state.questMarks) return cached.events;
  const marked = state.questMarks.some((mark) => mark.questId.startsWith('ev:'));
  const events = marked
    ? state.events.map((event) => {
        if (!eventMark(state, event)) return event;
        const status = eventStatus(state, event);
        const done = status === 'done';
        const partsDone =
          event.parts != null
            ? done
              ? event.parts
              : status === 'partial'
                ? Math.max(1, Math.min(event.parts - 1, event.partsDone || 1))
                : 0
            : event.partsDone;
        return done === Boolean(event.done) && partsDone === event.partsDone ? event : { ...event, done, partsDone };
      })
    : state.events;
  resolved.set(state.events, { marks: state.questMarks, events });
  return events;
}

/** The live events, resolved as `resolveEvents` does. */
export function useEvents(): GameEvent[] {
  const events = useApp((store) => store.state.events);
  const questMarks = useApp((store) => store.state.questMarks);
  return resolveEvents({ events, questMarks });
}

/** Marks an event done with Undo, the one way every quick tick finishes an event. */
export function completeEvent(event: Pick<GameEvent, 'id' | 'name'>): void {
  withUndo(`${event.name} done`, () => useApp.getState().setEventProgress(event.id, 'done'));
}
