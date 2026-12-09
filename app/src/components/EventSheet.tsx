import { useEffect, useId, useRef, useState } from 'react';
import {
  EVENT_PROGRESS_LABEL,
  eventProgress,
  presetForGame,
  setEventProgress,
  type EventProgress,
  type EventType,
  type BannerKind,
} from '@memoria/shared';
import { eventCategory, eventBannerKind } from '../event-category';
import { useApp } from '../store';
import { useShallow } from 'zustand/react/shallow';
import { useUI } from '../ui-store';
import { withUndo } from '../codes';
import { fmtDateTimeLocalInput, fmtDur, parseDateTimeLocalInput } from '../util';
import { rosterGames } from './roster';
import { confirmDiscard, Sheet, SheetFooter } from './Sheet';
import { Btn, Field, Segmented, Select, TextArea, TextInput, Toggle } from './ui';

const DAY = 86_400_000;
const TYPES: EventType[] = ['banner', 'event', 'cycle', 'maintenance', 'livestream', 'custom'];
const TYPE_NAMES: Record<EventType, string> = {
  banner: 'Banner',
  event: 'Event',
  cycle: 'Endgame cycle',
  maintenance: 'Maintenance',
  livestream: 'Livestream',
  custom: 'Other',
};

/** Add/edit an event from anywhere (Timeline, dashboard). */
export function EventSheet({ open, eventId, gameId }: { open: boolean; eventId?: string; gameId?: string }) {
  const state = useApp(
    useShallow((s) => ({ games: s.state.games, events: s.state.events, settings: s.state.settings })),
  );
  const upsertEvent = useApp((s) => s.upsertEvent);
  const deleteEvent = useApp((s) => s.deleteEvent);
  const closeSheet = useUI((s) => s.closeSheet);
  const formId = useId();
  const nameRef = useRef<HTMLInputElement>(null);
  const dateErrorId = useId();

  const games = rosterGames(state.games);
  const existing = eventId ? state.events.find((e) => e.id === eventId && !e.deleted) : undefined;
  const unavailable = Boolean(eventId && !existing);
  const [draftZone, setDraftZone] = useState(state.settings.localTz);

  const [draft, setDraft] = useState({
    gameId: gameId ?? games[0]?.id ?? '',
    name: '',
    type: 'event' as EventType,
    bannerKind: '' as BannerKind | '',
    category: 'teyvat' as 'teyvat' | 'miliastra',
    start: Date.now(),
    end: Date.now() + 7 * DAY,
    dailyTouch: false,
    notify: true,
    progress: 'none' as EventProgress,
    notes: '',
  });
  const [dateInputs, setDateInputs] = useState(() => ({
    start: fmtDateTimeLocalInput(draft.start, draftZone),
    end: fmtDateTimeLocalInput(draft.end, draftZone),
  }));
  const [savedDraft, setSavedDraft] = useState(() => JSON.stringify({ draft, dateInputs }));
  const dirty = JSON.stringify({ draft, dateInputs }) !== savedDraft;
  const invalidDates = {
    start: parseDateTimeLocalInput(dateInputs.start, draftZone) == null,
    end: parseDateTimeLocalInput(dateInputs.end, draftZone) == null,
  };
  // One verdict on the window, read by the error line, the save button and save
  // itself — three places that must never disagree about whether this is savable.
  const badWindow = invalidDates.start || invalidDates.end || draft.end <= draft.start;
  const selectedGame = games.find((game) => game.id === draft.gameId);
  const validDraft = Boolean(selectedGame && draft.name.trim() && !badWindow);

  /**
   * A typed date keeps the user's text even when it does not parse yet. Moving a
   * valid start carries a valid end with it, so the event keeps its length.
   */
  const setDate = (edge: 'start' | 'end', text: string) => {
    const parsed = parseDateTimeLocalInput(text, draftZone);
    const shiftEnd = edge === 'start' && parsed != null && !badWindow;
    const end = shiftEnd ? draft.end + (parsed - draft.start) : draft.end;
    setDateInputs((inputs) => ({
      ...inputs,
      [edge]: text,
      ...(shiftEnd ? { end: fmtDateTimeLocalInput(end, draftZone) } : {}),
    }));
    if (parsed != null) setDraft((current) => ({ ...current, [edge]: parsed, ...(shiftEnd ? { end } : {}) }));
  };
  const duration = badWindow ? null : draft.end - draft.start;

  useEffect(() => {
    if (!open) return;
    setDraftZone(state.settings.localTz);
    const nextDates = {
      start: fmtDateTimeLocalInput(existing?.start ?? Date.now(), state.settings.localTz),
      end: fmtDateTimeLocalInput(existing?.end ?? Date.now() + 7 * DAY, state.settings.localTz),
    };
    setDateInputs(nextDates);
    if (existing) {
      const nextDraft: typeof draft = {
        gameId: existing.gameId,
        name: existing.name,
        type: existing.type,
        bannerKind: eventBannerKind(existing) ?? '',
        category:
          eventCategory(
            games.find((game) => game.id === existing.gameId),
            existing,
          ) === 'miliastra'
            ? 'miliastra'
            : 'teyvat',
        start: existing.start,
        end: existing.end,
        dailyTouch: existing.dailyTouch,
        notify: existing.notify,
        progress: eventProgress(existing),
        notes: existing.notes ?? '',
      };
      setDraft(nextDraft);
      setSavedDraft(JSON.stringify({ draft: nextDraft, dateInputs: nextDates }));
    } else {
      const nextDraft = {
        gameId: gameId ?? games[0]?.id ?? '',
        name: '',
        type: 'event' as EventType,
        bannerKind: '' as BannerKind | '',
        category: 'teyvat' as 'teyvat' | 'miliastra',
        start: Date.now(),
        end: Date.now() + 7 * DAY,
        dailyTouch: false,
        notify: true,
        progress: 'none' as EventProgress,
        notes: '',
      };
      setDraft(nextDraft);
      setSavedDraft(JSON.stringify({ draft: nextDraft, dateInputs: nextDates }));
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, eventId]);

  // A new event starts at its name with a mouse; on touch that would raise the keyboard unasked.
  useEffect(() => {
    if (!open || eventId || !window.matchMedia('(pointer: fine)').matches) return;
    const frame = requestAnimationFrame(() => nameRef.current?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [open, eventId]);

  const save = (asNew = false) => {
    if (!validDraft || (unavailable && !asNew)) return;
    const { progress, ...fields } = draft;
    upsertEvent({
      ...(existing && !asNew ? { id: existing.id } : {}),
      ...fields,
      ...setEventProgress(progress),
      category: selectedGame && presetForGame(selectedGame)?.key === 'genshin' ? draft.category : undefined,
      bannerKind: draft.type === 'banner' ? draft.bannerKind || undefined : undefined,
      name: draft.name.trim(),
    });
    closeSheet();
  };

  return (
    <Sheet
      open={open}
      onClose={closeSheet}
      dirty={dirty}
      title={eventId ? 'Edit event' : 'New event'}
      footer={
        <SheetFooter
          start={
            existing && (
              // One click, then Undo: a second confirming click under the same spot was easy to double-tap.
              <Btn
                kind="danger"
                onClick={() => {
                  withUndo(`Deleted ${existing.name}`, () => deleteEvent(existing.id));
                  closeSheet();
                }}
              >
                Delete
              </Btn>
            )
          }
        >
          <Btn
            onClick={async () => {
              if (!dirty || (await confirmDiscard())) closeSheet();
            }}
          >
            Cancel
          </Btn>
          {/* A deleted event cannot be saved over, so its one way forward is a new copy. */}
          {unavailable ? (
            <Btn kind="primary" onClick={() => save(true)} disabled={!validDraft}>
              Add as new event
            </Btn>
          ) : (
            <Btn kind="primary" type="submit" form={formId} disabled={!validDraft}>
              {eventId ? 'Save' : 'Add event'}
            </Btn>
          )}
        </SheetFooter>
      }
    >
      <form
        id={formId}
        className="space-y-3"
        onSubmit={(event) => {
          event.preventDefault();
          save();
        }}
      >
        {unavailable && (
          <p role="alert" className="text-meta text-warn-fg">
            This event was deleted. Add it again to keep your draft.
          </p>
        )}
        {!selectedGame && (
          <p role="alert" className="text-meta text-warn-fg">
            {games.length ? 'Pick a game to save this event.' : 'Add a game first.'}
          </p>
        )}
        <fieldset className="min-w-0 space-y-3">
          <legend className="mb-3 text-body font-semibold">Event details</legend>
          <Field label="Game">
            <Select value={draft.gameId} onChange={(e) => setDraft({ ...draft, gameId: e.target.value })}>
              {games.map((g) => (
                <option key={g.id} value={g.id}>
                  {g.name}
                  {g.accountLabel ? ` · ${g.accountLabel}` : ''}
                  {g.paused ? ' · Paused' : ''}
                </option>
              ))}
            </Select>
          </Field>
          <Field label="Name">
            <TextInput
              ref={nameRef}
              placeholder="e.g. Lantern Rite, Character banner…"
              maxLength={500}
              value={draft.name}
              onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            />
          </Field>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <Field label="Type">
              <Select value={draft.type} onChange={(e) => setDraft({ ...draft, type: e.target.value as EventType })}>
                {TYPES.map((t) => (
                  <option key={t} value={t}>
                    {TYPE_NAMES[t]}
                  </option>
                ))}
              </Select>
            </Field>
            {draft.type === 'banner' && (
              <Field label="Banner tag">
                <Select
                  value={draft.bannerKind}
                  onChange={(event) => setDraft({ ...draft, bannerKind: event.target.value as BannerKind | '' })}
                >
                  <option value="">Choose tag</option>
                  <option value="other">Banner (other)</option>
                  <option value="character">Character banner</option>
                  <option value="weapon">Weapon banner</option>
                  <option value="support">Support banner</option>
                  <option value="memory">Memory banner</option>
                </Select>
              </Field>
            )}
            {draft.type !== 'maintenance' &&
              draft.type !== 'livestream' &&
              games.some((game) => game.id === draft.gameId && presetForGame(game)?.key === 'genshin') && (
                <Field label="Genshin world" className="sm:col-span-2">
                  <Select
                    value={draft.category}
                    onChange={(event) => setDraft({ ...draft, category: event.target.value as 'teyvat' | 'miliastra' })}
                  >
                    <option value="teyvat">Teyvat</option>
                    <option value="miliastra">Miliastra Wonderland</option>
                  </Select>
                </Field>
              )}
          </div>
        </fieldset>
        <fieldset className="min-w-0 space-y-3 border-t border-line-edge pt-4">
          <legend className="pr-2 text-body font-semibold">Schedule</legend>
          <p className="text-caption text-muted">Times in {draftZone}</p>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <Field label="Starts">
              <TextInput
                type="datetime-local"
                value={dateInputs.start}
                onChange={(e) => setDate('start', e.target.value)}
                aria-invalid={invalidDates.start || undefined}
                aria-describedby={invalidDates.start ? dateErrorId : undefined}
              />
            </Field>
            <Field label="Ends">
              <TextInput
                type="datetime-local"
                value={dateInputs.end}
                onChange={(e) => setDate('end', e.target.value)}
                aria-invalid={invalidDates.end || draft.end <= draft.start || undefined}
                aria-describedby={badWindow ? dateErrorId : undefined}
              />
            </Field>
          </div>
          {badWindow ? (
            <p id={dateErrorId} role="alert" className="text-caption text-danger-fg">
              {invalidDates.start || invalidDates.end
                ? 'Enter a full date and time.'
                : 'The end must be after the start.'}
            </p>
          ) : (
            <p className="text-caption text-dim">Duration: {fmtDur(draft.end - draft.start)}</p>
          )}
          <div className="flex flex-wrap items-center gap-2" role="group" aria-label="Set event duration">
            <span className="text-caption text-muted">End after</span>
            {[1, 3, 7, 14, 42].map((days) => (
              <Btn
                key={days}
                aria-label={`End ${days} ${days === 1 ? 'day' : 'days'} after start`}
                aria-pressed={duration === days * DAY}
                disabled={invalidDates.start}
                onClick={() => {
                  setDraft({ ...draft, end: draft.start + days * DAY });
                  setDateInputs((inputs) => ({
                    ...inputs,
                    end: fmtDateTimeLocalInput(draft.start + days * DAY, draftZone),
                  }));
                }}
              >
                {days}d
              </Btn>
            ))}
          </div>
        </fieldset>
        <Field label="Notes">
          <TextArea
            maxLength={20_000}
            value={draft.notes}
            onChange={(e) => setDraft({ ...draft, notes: e.target.value })}
            placeholder="Rewards, links, notes…"
          />
        </Field>
        <fieldset className="min-w-0 space-y-4 border-t border-line-edge pt-4">
          <legend className="pr-2 text-body font-semibold">Tracking</legend>
          {games.find((game) => game.id === draft.gameId)?.paused && (
            <p className="text-caption text-muted">Game paused. Its events are hidden.</p>
          )}
          <Toggle
            checked={draft.dailyTouch}
            onChange={(v) => setDraft({ ...draft, dailyTouch: v })}
            label="Daily check-in"
          />
          <Toggle
            checked={draft.notify}
            onChange={(v) => setDraft({ ...draft, notify: v })}
            label="On Today and in reminders"
          />
          <div>
            <span aria-hidden className="mb-1 block text-meta font-medium text-muted">
              Status
            </span>
            <Segmented
              ariaLabel="Status"
              value={draft.progress}
              onChange={(progress) => setDraft({ ...draft, progress })}
              options={(['none', 'partial', 'done'] as const).map((value) => ({
                value,
                label: EVENT_PROGRESS_LABEL[value],
              }))}
            />
          </div>
        </fieldset>
      </form>
    </Sheet>
  );
}
