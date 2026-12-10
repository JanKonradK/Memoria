import {
  ACTION_SPECS,
  AppActionSchema,
  applyAction,
  applyConnectorObservation as applyObservation,
  checklistFor,
  checkpoint,
  collapseSourceTwins,
  compactState,
  CUSTOM_QUEST_PREFIX,
  effectiveCountTarget,
  effectiveTimerDurationMinutes,
  emptyHistory,
  emptyState,
  eventPartsPatch,
  eventProgressPatch,
  eventStatus,
  isTickableDaily,
  mergeState,
  nextNoteSort,
  normalizeState,
  recordAction,
  restoreCheckpoint,
  safeParseAppState,
  stampChanges,
  thinStateSnapshots,
  TOMBSTONE_RETENTION_MS,
  undoAction,
  type ActionProvenance,
  type AlertRule,
  type AppAction,
  type AppState,
  type Cadence,
  type ConnectorObservation,
  type CustomQuest,
  type EventProgress,
  type Game,
  type GameCode,
  type GamePreset,
  type LocalHistory,
  type Note,
  type NotificationStyle,
  type ObservationProvenance,
  type QuestState,
  type QuickChip,
  type Reminder,
  type RemoteEventImportResult,
  type Resource,
  type Settings,
  type Task,
} from '@memoria/shared';
import { create } from 'zustand';
import { uid } from './util';
import {
  adjustEnergyGainState,
  applyScreenshotReadingsState,
  moveResourceState,
  upsertResourceState,
  type ScreenshotReadingsInput,
} from './store/energy';
import {
  applyEventUpsert,
  importRemoteEventsAction,
  liveEvent,
  seedBundledEvents,
  writeEventProgress,
  type EventUpsert,
} from './store/events';
import {
  addBlankGameState,
  addGameFromPresetState,
  buildAddedGameCodes,
  collectMissingPresetTasks,
  completeDailiesState,
  completeTimerTaskState,
  deleteGameState,
  type GameCodeEntry,
  type GamePresetOverrides,
} from './store/games';
import {
  actionProvenance,
  manualCompletion,
  now,
  patchEntity,
  patchIn,
  patchSettings,
  sameJson,
  tombstone,
  tombstoneEntity,
  upsert,
} from './store/helpers';
import {
  announceMutation,
  bindPersistenceStore,
  clearStoredData,
  closeTabSyncForTest,
  ensureDailyCheckpoint,
  flushPersist,
  loadStoredDocument,
  needsLegacyRepair,
  persist,
} from './store/persistence';

export { closeTabSyncForTest, flushPersist, seedBundledEvents };
export type { GameCodeEntry, ScreenshotReadingsInput };

type SyncStatus = 'idle' | 'syncing' | 'ok' | 'error';

/**
 * Cloud-folder sync (cloud-sync.ts) reports separately from the launcher sync
 * above. The two are independent — a launcher window may also be syncing a file
 * in Drive — and collapsing them into one status would make either one's error
 * look like the other's.
 */
export type CloudStatus = 'unsupported' | 'off' | 'needs-permission' | 'idle' | 'syncing' | 'ok' | 'error';

/** Replaces one live game's saved codes under `label`, so the change lands in history and Undo. */
function patchGameCodes(
  batch: AppStore['batch'],
  gameId: string,
  label: string,
  change: (codes: GameCode[]) => GameCode[],
): void {
  batch((s) => {
    const game = s.games.find((item) => item.id === gameId && !item.deleted);
    if (!game) return s;
    return patchEntity(s, 'games', gameId, { codes: change(game.codes ?? []) });
  }, label);
}

/**
 * Applies one shared action as one history entry under `label`. Returns the
 * action that puts it back; undefined for an invalid action or a no-op.
 */
function runAction(action: AppAction, provenance: ActionProvenance, label: string): AppAction | undefined {
  const parsed = AppActionSchema.safeParse(action);
  if (!parsed.success) return undefined;
  let undo: AppAction | undefined;
  useApp.getState().batch((state) => {
    const result = applyAction(state, parsed.data, { ...provenance, now: now(), makeId: uid });
    undo = result.undoAction;
    return result.state;
  }, label);
  return undo;
}

export interface AppStore {
  history: LocalHistory;
  undoActivity(id: string): void;
  restoreSavedCheckpoint(id: string): void;
  completeDailies(gameId: string): string | undefined;
  state: AppState;
  loaded: boolean;
  loadError: string;
  saveError: string;
  syncStatus: SyncStatus;
  syncError: string;
  lastSyncAt: number | null;
  cloudStatus: CloudStatus;
  cloudError: string;
  cloudFileName: string;
  lastCloudSyncAt: number | null;

  load(): Promise<void>;
  clearLocalData(): Promise<void>;
  /** Replace state (sync merge / import) without re-announcing a local mutation. */
  replaceState(next: AppState): void;
  setSyncStatus(status: SyncStatus, error?: string): void;
  setCloudStatus(status: CloudStatus, error?: string): void;
  setCloudFileName(name: string): void;
  mutate(fn: (s: AppState) => AppState): void;
  batch(fn: (s: AppState) => AppState, label?: string): void;
  /**
   * Applies one shared action (`@memoria/shared` actions.ts) as one history
   * entry. Returns the action that puts it back; undefined when the action is
   * invalid or changes nothing.
   */
  dispatchAction(action: AppAction, provenance?: ActionProvenance): AppAction | undefined;

  addGameFromPreset(preset: GamePreset, over: GamePresetOverrides): string;
  addBlankGame(name: string): string;
  updateGame(id: string, patch: Partial<Game>): void;
  deleteGame(id: string): void;
  /** Saves new redemption codes for one game, skipping any it has (any case). Returns how many were added. */
  addGameCodes(gameId: string, entries: GameCodeEntry[]): number;
  toggleGameCodeRedeemed(gameId: string, codeId: string): void;
  removeGameCode(gameId: string, codeId: string): void;

  upsertResource(res: Partial<Resource> & { gameId: string }): void;
  deleteResource(id: string): void;
  moveResource(id: string, direction: -1 | 1): void;
  upsertChip(chip: Partial<QuickChip> & { gameId: string }): void;
  deleteChip(id: string): void;

  /** `provenance` marks a reading that came from somewhere other than the player's hand (a screenshot). */
  setEnergy(resourceId: string, value: number, reserve?: number, provenance?: ObservationProvenance): void;
  /**
   * Everything the player confirmed from one screenshot, as one history entry:
   * bars, task progress and savings. One Undo restores all of it.
   */
  applyScreenshotReadings(input: ScreenshotReadingsInput): void;
  /** Writes a live account reading into one game. Returns how many records changed. */
  applyConnectorObservation(gameId: string, obs: ConnectorObservation): number;
  adjustEnergy(resourceId: string, delta: number): void;
  importRemoteEvents(payload: unknown): RemoteEventImportResult;

  setTaskDone(taskId: string, periodKey: string, done: boolean): void;
  restartTaskTimer(taskId: string, periodKey: string): void;
  advanceTaskTimer(taskId: string, periodKey: string, minutes: number): void;
  setTaskCount(taskId: string, periodKey: string, countDone: number): void;
  addTask(gameId: string, name: string, cadence: Cadence, intervalDays?: number): void;
  /** Add preset tasks this game is missing (presets grow; existing games do not). */
  addMissingPresetTasks(gameId: string): number;
  /** The same, for every tracked game, in one write. */
  addMissingPresetTasksEverywhere(): number;
  updateTask(id: string, patch: Partial<Task>): void;
  deleteTask(id: string): void;

  upsertEvent(ev: EventUpsert): void;
  upsertEvents(list: EventUpsert[]): void;
  deleteEvent(id: string): void;
  /** Every surface that ticks an event goes through these three, so a stored part count is kept. */
  setEventProgress(eventId: string, progress: EventProgress): void;
  /** Done when not done; not started when done. */
  toggleEventDone(eventId: string): void;
  setEventPartsDone(eventId: string, partsDone: number): void;

  upsertRule(rule: Partial<AlertRule> & { type: AlertRule['type']; gameId: string | null }): void;
  clearRule(type: AlertRule['type'], gameId: string | null): void;

  addReminder(message: string, at: number, gameId: string | null, repeatDays?: number, style?: NotificationStyle): void;
  deleteReminder(id: string): void;
  updateReminder(
    id: string,
    patch: Pick<Reminder, 'message' | 'at'> & { repeatDays?: number | null; style?: NotificationStyle | null },
  ): void;

  updateSettings(patch: Partial<Settings>): void;
  /** Sets or clears (null) marks on quests and quest parts; one mark and many take the same path. */
  setQuestMarks(gameId: string, marks: { questId: string; partId?: string; state: QuestState | null }[]): void;
  saveCustomQuest(quest: Omit<CustomQuest, 'updatedAt' | 'id'> & { id?: string }): string;
  /** Creates a note, or changes the fields given of an existing one. Returns its id. */
  saveNote(note: Partial<Omit<Note, 'updatedAt'>>): string;
  deleteNote(id: string): void;
  /** Brings a deleted note back, as it was. */
  restoreNote(id: string): void;
  deleteCustomQuest(id: string): void;
  /** Record catch-up digests as read for a game preset, on every device. */
  markCatchUpRead(presetKey: string, keys: string[]): void;
  importJson(text: string): boolean;
}

export const useApp = create<AppStore>((set, get) => {
  const addMissingForGames = (games: Game[]): number => {
    const added = collectMissingPresetTasks(get().state, games, now());
    if (added.length === 0) return 0;
    get().mutate((s) => ({ ...s, tasks: [...s.tasks, ...added] }));
    return added.length;
  };

  const handle = { getState: get, setState: set };

  return {
    history: emptyHistory(uid()),
    state: emptyState(),
    loaded: false,
    loadError: '',
    saveError: '',
    syncStatus: 'idle',
    syncError: '',
    lastSyncAt: null,
    cloudStatus: 'off',
    cloudError: '',
    cloudFileName: '',
    lastCloudSyncAt: null,

    load: () => loadStoredDocument(handle),
    clearLocalData: () => clearStoredData(handle),

    replaceState(next) {
      // A merge can bring in another device's copy of an imported event. The
      // repair tombstones it, and that change has to go back out to the peers.
      const collapsed = collapseSourceTwins(next, now());
      const repair = collapsed !== next ? stampChanges(next, collapsed, get().history, now()) : null;
      const repaired = repair?.state ?? next;
      const before = get().state;
      if (sameJson(before, repaired)) return;
      const history = recordAction(
        repair ? { ...get().history, clock: repair.clock } : get().history,
        before,
        repaired,
        'Sync arrivals',
        now(),
        uid(),
      );
      set({ state: repaired, history });
      persist(repaired, history, { broadcast: false });
      if (repaired !== next) announceMutation();
    },

    setSyncStatus(status, error = '') {
      set({ syncStatus: status, syncError: error, ...(status === 'ok' ? { lastSyncAt: now() } : {}) });
    },

    setCloudStatus(status, error = '') {
      set({ cloudStatus: status, cloudError: error, ...(status === 'ok' ? { lastCloudSyncAt: now() } : {}) });
    },

    setCloudFileName(name) {
      set({ cloudFileName: name });
    },

    mutate(fn) {
      get().batch(fn);
    },

    dispatchAction(action, provenance = { via: 'ui' }) {
      return runAction(action, provenance, ACTION_SPECS[action.kind]?.label ?? 'Edit');
    },

    batch(fn, label = 'Edit') {
      const state = get().state;
      const changed = fn(state);
      if (changed === state) return;
      let history = get().history;
      const at = now();
      if (label.includes('import') || label === 'Feed import' || label === 'Restore checkpoint')
        history = checkpoint(history, state, `Before ${label.toLowerCase()}`, at, uid());
      const daily = ensureDailyCheckpoint(history, state, at);
      history = daily.history;
      const stamped = stampChanges(state, collapseSourceTwins(changed, at), history, at);
      if (sameJson(state, stamped.state)) return;
      const recorded = recordAction({ ...history, clock: stamped.clock }, state, stamped.state, label, at, uid());
      // No entry means no row changed, only their order, so nothing carries the
      // new clock. Keeping the history object skips rewriting its whole blob.
      if (recorded.journal !== history.journal) history = recorded;
      // Retention, not an edit: neither compaction nor reading thinning is journaled.
      // Thinning here keeps the document every sync sends within the schema limit.
      const finalState = thinStateSnapshots(
        daily.added ? compactState(stamped.state, at - TOMBSTONE_RETENTION_MS) : stamped.state,
      );
      set({ state: finalState, history });
      persist(finalState, history, { broadcast: true });
      announceMutation();
    },

    undoActivity(id) {
      const history = get().history;
      const index = history.journal.findIndex((entry) => entry.id === id);
      const entry = history.journal[index];
      if (!entry || entry.undone) return;
      const next = undoAction(get().state, entry, history.journal.slice(index + 1));
      // Mark together with the inverse in the same durable document.
      set({
        history: {
          ...history,
          journal: history.journal.map((item) => (item.id === id ? { ...item, undone: true } : item)),
        },
      });
      get().batch(() => next, `Undo: ${entry.label}`);
      persist(get().state, get().history, { broadcast: true });
    },

    restoreSavedCheckpoint(id) {
      const saved = get().history.checkpoints.find((item) => item.id === id);
      if (saved) get().batch((state) => restoreCheckpoint(state, normalizeState(saved.state)), 'Restore checkpoint');
    },

    completeDailies(gameId) {
      const state = get().state;
      const game = state.games.find((item) => item.id === gameId && !item.deleted);
      if (!game || game.paused) return;
      const tasks = checklistFor(state, game, now()).filter(isTickableDaily);
      if (!tasks.length) return;
      get().batch((s) => completeDailiesState(s, tasks, now()), `Complete dailies: ${game.name}`);
      return get().history.journal.at(-1)?.id;
    },

    addGameFromPreset(preset, over) {
      const gameId = uid();
      const t = now();
      get().mutate((s) => addGameFromPresetState(s, gameId, preset, over, t));
      return gameId;
    },

    addBlankGame(name) {
      const gameId = uid();
      const t = now();
      get().mutate((s) => addBlankGameState(s, gameId, name, t));
      return gameId;
    },

    updateGame: (id, patch) => get().mutate((s) => patchEntity(s, 'games', id, patch)),
    deleteGame: (id) => get().mutate((s) => deleteGameState(s, id)),

    addGameCodes(gameId, entries) {
      const game = get().state.games.find((item) => item.id === gameId && !item.deleted);
      if (!game) return 0;
      const added = buildAddedGameCodes(game, entries, now());
      if (added.length === 0) return 0;
      patchGameCodes(get().batch, gameId, 'Add codes', (codes) => [...codes, ...added]);
      return added.length;
    },

    toggleGameCodeRedeemed(gameId, codeId) {
      const game = get().state.games.find((item) => item.id === gameId && !item.deleted);
      const code = game?.codes?.find((item) => item.id === codeId);
      if (!code) return;
      runAction(
        { kind: 'code.redeem', gameId, codeId, redeemed: !code.redeemed },
        { via: 'ui' },
        code.redeemed ? 'Unmark code' : 'Mark code redeemed',
      );
    },

    removeGameCode(gameId, codeId) {
      const game = get().state.games.find((item) => item.id === gameId && !item.deleted);
      if (!game?.codes?.some((item) => item.id === codeId)) return;
      patchGameCodes(get().batch, gameId, 'Remove code', (codes) => codes.filter((item) => item.id !== codeId));
    },

    upsertResource: (res) => get().mutate((s) => upsertResourceState(s, res)),
    moveResource: (id, direction) => get().mutate((s) => moveResourceState(s, id, direction)),
    deleteResource: (id) => get().mutate((s) => tombstoneEntity(s, 'resources', id)),

    upsertChip(chip) {
      get().mutate((s) => {
        if (chip.id && s.chips.some((c) => c.id === chip.id)) return patchEntity(s, 'chips', chip.id, chip);
        const item: QuickChip = {
          id: chip.id ?? uid(),
          gameId: chip.gameId,
          label: chip.label ?? 'Spend',
          delta: chip.delta ?? -20,
          sort: chip.sort ?? s.chips.filter((c) => c.gameId === chip.gameId && !c.deleted).length,
          updatedAt: now(),
        };
        return { ...s, chips: [...s.chips, item] };
      });
    },

    deleteChip: (id) => get().mutate((s) => tombstoneEntity(s, 'chips', id)),

    setEnergy(resourceId, value, reserve, provenance) {
      runAction(
        { kind: 'energy.set', resourceId, value, ...(reserve != null ? { reserve } : {}) },
        actionProvenance(provenance),
        'Edit',
      );
    },

    applyScreenshotReadings: (input) =>
      get().batch((start) => applyScreenshotReadingsState(start, input), 'Screenshot reading'),

    applyConnectorObservation(gameId, obs) {
      let applied = 0;
      get().batch((s) => {
        const result = applyObservation(s, gameId, obs, now(), uid(), uid);
        applied = result.applied;
        return result.applied > 0 ? result.state : s;
      }, 'Live reading sync');
      return applied;
    },

    adjustEnergy(resourceId, delta) {
      // A spend is the shared action; a gain has no action of its own yet.
      if (delta < 0 && Number.isFinite(delta)) {
        runAction({ kind: 'energy.spend', resourceId, amount: -delta, opId: uid() }, { via: 'ui' }, 'Edit');
        return;
      }
      get().mutate((s) => adjustEnergyGainState(s, resourceId, delta));
    },

    importRemoteEvents: (payload) => importRemoteEventsAction(get().state, payload, get().batch),

    setTaskDone(taskId, periodKey, done) {
      const at = now();
      get().mutate((s) => ({
        ...s,
        completions: upsert(s.completions, manualCompletion(taskId, periodKey, done, at)),
      }));
    },

    restartTaskTimer(taskId, periodKey) {
      const t = now();
      const task = get().state.tasks.find((item) => item.id === taskId);
      if (!task) return;
      const timerEndsAt = t + effectiveTimerDurationMinutes(task) * 60_000;
      get().mutate((s) => completeTimerTaskState(s, taskId, periodKey, timerEndsAt, t));
    },

    advanceTaskTimer(taskId, periodKey, minutes) {
      const t = now();
      const task = get().state.tasks.find((item) => item.id === taskId);
      if (!task) return;
      if (task.timerStepMinutes == null) {
        get().restartTaskTimer(taskId, periodKey);
        return;
      }
      if (task.timerEndsAt == null || !Number.isFinite(minutes) || minutes <= 0) return;
      const timerEndsAt = Math.max(t, task.timerEndsAt - minutes * 60_000);
      get().mutate((s) => completeTimerTaskState(s, taskId, periodKey, timerEndsAt, t));
    },

    setTaskCount(taskId, periodKey, countDone) {
      const at = now();
      const task = get().state.tasks.find((item) => item.id === taskId);
      const done = countDone >= (task ? effectiveCountTarget(task) : 1);
      get().mutate((s) => ({
        ...s,
        completions: upsert(s.completions, manualCompletion(taskId, periodKey, done, at, { countDone })),
      }));
    },

    addTask(gameId, name, cadence, intervalDays = 2) {
      const t = now();
      get().mutate((s) => ({
        ...s,
        tasks: [
          ...s.tasks,
          {
            id: uid(),
            gameId,
            name,
            cadence,
            intervalDays,
            anchorAt: t,
            sort: s.tasks.filter((x) => x.gameId === gameId).length,
            updatedAt: t,
          },
        ],
      }));
    },

    addMissingPresetTasks(gameId) {
      const game = get().state.games.find((candidate) => candidate.id === gameId);
      return game ? addMissingForGames([game]) : 0;
    },

    addMissingPresetTasksEverywhere: () => addMissingForGames(get().state.games.filter((game) => !game.deleted)),

    updateTask: (id, patch) => get().mutate((s) => patchEntity(s, 'tasks', id, patch)),
    deleteTask: (id) => get().mutate((s) => tombstoneEntity(s, 'tasks', id)),

    upsertEvent: (ev) => get().upsertEvents([ev]),

    upsertEvents(list) {
      if (list.length === 0) return;
      get().batch((s) => {
        const byId = new Map(s.events.map((event) => [event.id, event]));
        for (const event of list) applyEventUpsert(byId, event);
        return { ...s, events: [...byId.values()] };
      });
    },

    deleteEvent: (id) => get().mutate((s) => tombstoneEntity(s, 'events', id)),

    setEventProgress: (eventId, progress) =>
      get().batch((s) => writeEventProgress(s, eventId, (event) => eventProgressPatch(event, progress))),

    toggleEventDone(eventId) {
      const state = get().state;
      const event = liveEvent(state, eventId);
      if (event) get().setEventProgress(eventId, eventStatus(state, event) === 'done' ? 'none' : 'done');
    },

    setEventPartsDone: (eventId, partsDone) =>
      get().batch((s) => writeEventProgress(s, eventId, (event) => eventPartsPatch(event, partsDone))),

    upsertRule(rule) {
      get().mutate((s) => {
        const existing = s.alertRules.find((r) => r.type === rule.type && r.gameId === rule.gameId && !r.deleted);
        if (existing) return patchEntity(s, 'alertRules', existing.id, rule);
        const item: AlertRule = {
          id: uid(),
          gameId: rule.gameId,
          type: rule.type,
          thresholdMinutes: rule.thresholdMinutes ?? 120,
          enabled: rule.enabled ?? true,
          updatedAt: now(),
        };
        return { ...s, alertRules: [...s.alertRules, item] };
      });
    },

    clearRule: (type, gameId) =>
      get().mutate((s) =>
        tombstoneEntity(s, 'alertRules', (r) => r.type === type && r.gameId === gameId && !r.deleted),
      ),

    addReminder(message, at, gameId, repeatDays, style) {
      const repeat = repeatDays && repeatDays >= 1 ? { repeatDays: Math.min(365, Math.round(repeatDays)) } : {};
      // A repeating reminder set in the past starts at its next turn still to come.
      const t = now();
      const every = (repeat.repeatDays ?? 0) * 86_400_000;
      const first = every && at <= t ? at + Math.ceil((t - at + 1) / every) * every : at;
      get().mutate((s) => ({
        ...s,
        reminders: [
          ...s.reminders,
          {
            id: uid(),
            gameId,
            message,
            at: first,
            ...repeat,
            ...(style ? { style } : {}),
            updatedAt: now(),
          } satisfies Reminder,
        ],
      }));
    },

    updateReminder(id, patch) {
      if (!patch.message.trim() || !Number.isFinite(patch.at)) return;
      get().mutate((s) => {
        if (!s.reminders.some((item) => item.id === id && !item.deleted)) return s;
        const changes: Partial<Reminder> = { message: patch.message.trim(), at: patch.at };
        if (patch.repeatDays !== undefined)
          changes.repeatDays = patch.repeatDays ? Math.min(365, Math.round(patch.repeatDays)) : undefined;
        if (patch.style !== undefined) changes.style = patch.style ?? undefined;
        return patchEntity(s, 'reminders', id, changes);
      });
    },

    deleteReminder: (id) => get().mutate((s) => tombstoneEntity(s, 'reminders', id)),

    setQuestMarks(gameId, marks) {
      if (!marks.length) return;
      runAction(
        {
          kind: 'track.markMany',
          gameId,
          marks: marks.map(({ questId, partId, state }) => ({
            ref: partId != null ? `${questId}|${partId}` : questId,
            state,
          })),
        },
        { via: 'ui' },
        'Edit',
      );
    },

    saveCustomQuest(quest) {
      const id = quest.id ?? uid();
      get().mutate((s) => ({
        ...s,
        customQuests: upsert(s.customQuests, { ...quest, id, updatedAt: now() }),
      }));
      return id;
    },

    saveNote(patch) {
      const id = patch.id ?? uid();
      get().mutate((s) => {
        const existing = s.notes.find((note) => note.id === id);
        // Saving what is already there (a blur with no edit) changes nothing.
        const same = (Object.keys(patch) as (keyof typeof patch)[]).every((key) =>
          Object.is(existing?.[key], patch[key]),
        );
        if (existing && !existing.deleted && same) return s;
        const row: Note = existing
          ? { ...existing, ...patch, id, updatedAt: now() }
          : {
              gameId: null,
              title: '',
              body: '',
              sort: nextNoteSort(s.notes),
              ...patch,
              id,
              updatedAt: now(),
            };
        return { ...s, notes: upsert(s.notes, row) };
      });
      return id;
    },

    deleteNote(id) {
      get().mutate((s) =>
        s.notes.some((note) => note.id === id && !note.deleted) ? tombstoneEntity(s, 'notes', id) : s,
      );
    },

    restoreNote(id) {
      get().mutate((s) =>
        s.notes.some((note) => note.id === id && note.deleted)
          ? { ...s, notes: patchIn(s.notes, id, { deleted: false }) }
          : s,
      );
    },

    deleteCustomQuest(id) {
      get().mutate((s) => {
        const quest = s.customQuests.find((item) => item.id === id);
        if (!quest) return s;
        const lineId = `${CUSTOM_QUEST_PREFIX}${id}`;
        return {
          ...s,
          customQuests: tombstone(s.customQuests, (item) => item.id === id),
          questMarks: tombstone(
            s.questMarks,
            (mark) => mark.gameId === quest.gameId && mark.questId === lineId && !mark.deleted,
          ),
        };
      });
    },

    updateSettings: (patch) => get().mutate((s) => patchSettings(s, patch, now(), true)),

    markCatchUpRead(presetKey, keys) {
      get().mutate((s) => {
        const current = s.settings.catchUpSeen?.[presetKey] ?? [];
        const next = [...new Set([...current, ...keys])].sort();
        if (next.length === current.length) return s;
        return patchSettings(s, { catchUpSeen: { ...s.settings.catchUpSeen, [presetKey]: next } });
      });
    },

    importJson(text) {
      try {
        const raw = JSON.parse(text) as unknown;
        // Schema-validate the CANDIDATE, not just the preview. Settings.tsx
        // already validates what it shows the user, but this used to commit the
        // original object through `normalizeState`, which only coerces — so a
        // hand-edited or corrupt backup could put values into storage that the
        // launcher would later reject, leaving the device wedged. Refuse the
        // whole import instead: unlike a load, there is a real user standing here
        // who can be told the file is bad, and their existing state is intact.
        // A backup file is not a peer: an older one is migrated like local data
        // (the schema refuses a newer one). The protocol gate is for live sync.
        const parsed = safeParseAppState(raw);
        if (!parsed.success) return false;
        // Imports do not go through stateForStorage, so apply the shared schema
        // migrations at this boundary too. Keep original clocks so impossible
        // future readings are discarded before merge, as they are for sync.
        // Schema transforms would promote them to now.
        const migrated = normalizeState(raw);
        get().batch((s) => mergeState(s, migrated), 'Backup import');
        // An old backup's legacy repairs follow once their module has loaded.
        if (needsLegacyRepair(get().state)) {
          void import('./legacy-import').then(({ migrateGenshinBadge, migrateLegacyIdentity }) =>
            get().batch((s) => migrateLegacyIdentity(migrateGenshinBadge(s, now()).state, now()).state, 'Migration'),
          );
        }
        return true;
      } catch {
        return false;
      }
    },
  };
});

bindPersistenceStore(useApp);
