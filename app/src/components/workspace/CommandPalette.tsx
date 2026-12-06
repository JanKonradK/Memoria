import { useDeferredValue, useId, useMemo, useState, type KeyboardEvent } from 'react';
import {
  buildGameTree,
  checklistFor,
  parseQuickEntry,
  presetForGame,
  primaryRegen,
  type AppAction,
  type Game,
  type QuickEntry,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI, type Tab } from '../../ui-store';
import { useEvents } from '../../event-status';
import { useQuestCatalogs } from '../../data/quest-catalogs';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { openGame } from '../../workspace-navigation';
import { rosterGames } from '../roster';
import { Sheet } from '../Sheet';
import { sweepCheckIns, sweepTargets } from '../today/SweepButton';
import { spendWithUndo } from './GameStrip';

export interface PaletteCommand {
  id: string;
  group: 'Entry' | 'Places' | 'Games' | 'Actions' | 'Backlog';
  label: string;
  detail?: string;
  /** Other words it answers to. */
  keywords?: string;
  run: () => void;
}

const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };
const MAX_SHOWN = 30;
const MAX_NODES = 8;
const PLACES: { tab: Tab; label: string; keywords: string }[] = [
  { tab: 'today', label: 'Today', keywords: 'home steps' },
  { tab: 'backlog', label: 'Backlog', keywords: 'tree quests events notes' },
  { tab: 'timeline', label: 'Calendar', keywords: 'timeline lanes month' },
  { tab: 'settings', label: 'Settings', keywords: 'preferences options' },
];

const fold = (value: string) =>
  value
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

/** Every word of the query appears in the command's label, detail or keywords. */
export function matchesCommand(command: Pick<PaletteCommand, 'label' | 'detail' | 'keywords'>, query: string): boolean {
  const words = fold(query).split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const text = fold(`${command.label} ${command.detail ?? ''} ${command.keywords ?? ''}`);
  return words.every((word) => text.includes(word));
}

function dispatchWithUndo(action: AppAction, text: string): void {
  const undo = useApp.getState().dispatchAction(action, { via: 'action' });
  if (undo) useUI.getState().showUndo(text, () => useApp.getState().dispatchAction(undo));
}

/** What a typed sentence does, run with Undo; an event is added and can be undone the same way. */
export function runQuickEntry(entry: QuickEntry): void {
  if (entry.kind === 'action') {
    if (entry.action.kind === 'energy.spend') {
      spendWithUndo(entry.action.resourceId, entry.action.amount, entry.label);
      return;
    }
    dispatchWithUndo(entry.action, entry.label);
    return;
  }
  const store = useApp.getState();
  const before = store.history.journal.at(-1)?.id;
  store.upsertEvent({ gameId: entry.gameId, name: entry.draft.name, type: entry.draft.type, end: entry.draft.end });
  const after = useApp.getState().history.journal.at(-1);
  if (after && after.id !== before)
    useUI.getState().showUndo(`Added ${entry.draft.name}`, () => useApp.getState().undoActivity(after.id));
}

/**
 * Ctrl+K: one box for going anywhere and doing the common things. Places,
 * games and their drawers, any quest or event in the Backlog, ticking a
 * daily, spending energy, marking a code, claiming check-ins, and a typed
 * sentence ("Genshin resin 140", "HSR banner ends Tue 18:00") shown with
 * the server and local time before it runs.
 */
export function CommandPalette({ open, onClose, now: fixedNow }: { open: boolean; onClose: () => void; now?: number }) {
  // One clock per opening, so the lists hold still while typing.
  const [openedAt] = useState(() => Date.now());
  const now = fixedNow ?? openedAt;
  const state = useApp((store) => store.state);
  const events = useEvents();
  const [query, setQuery] = useState('');
  const deferred = useDeferredValue(query);
  const [active, setActive] = useState(0);
  const listId = useId();
  const games = useMemo(() => rosterGames(state.games), [state.games]);
  const presetOf = (game: Game) => game.presetKey ?? presetForGame(game)?.key ?? null;
  const searching = deferred.trim().length >= 2;
  const catalogs = useQuestCatalogs(searching ? games.map(presetOf) : []);

  const base = useMemo<PaletteCommand[]>(() => {
    const out: PaletteCommand[] = [];
    for (const place of PLACES)
      out.push({
        id: `place:${place.tab}`,
        group: 'Places',
        label: `Go to ${place.label}`,
        keywords: place.keywords,
        run: () => useUI.getState().setTab(place.tab),
      });
    for (const game of games) {
      out.push({
        id: `game:${game.id}`,
        group: 'Games',
        label: `Open ${game.name}`,
        detail: game.short,
        run: () => openGame(game.id),
      });
      out.push({
        id: `drawer:${game.id}`,
        group: 'Games',
        label: `${game.short || game.name} drawer`,
        detail: 'Resources, pulls, codes',
        keywords: game.name,
        run: () => useUI.getState().openDrawer(game.id),
      });
    }
    const live = games.filter((game) => !game.paused);
    const checklist = live.flatMap((game) => checklistFor(state, game, now));
    for (const item of checklist) {
      if (item.cadence !== 'daily' || item.done || item.mode !== 'check') continue;
      const game = games.find((entry) => entry.id === item.gameId)!;
      out.push({
        id: `daily:${item.taskId}`,
        group: 'Actions',
        label: `Complete ${item.name}`,
        detail: game.short || game.name,
        keywords: 'daily tick done',
        run: () =>
          dispatchWithUndo(
            { kind: 'daily.complete', taskId: item.taskId, periodKey: item.periodKey, done: true },
            `${item.name} done`,
          ),
      });
    }
    for (const chip of state.chips) {
      if (chip.deleted || chip.delta >= 0) continue;
      const game = live.find((entry) => entry.id === chip.gameId);
      const res = game ? primaryRegen(state, game.id) : undefined;
      if (!game || !res) continue;
      out.push({
        id: `spend:${chip.id}`,
        group: 'Actions',
        label: `Spend ${-chip.delta} ${res.name}`,
        detail: `${game.short || game.name} · ${chip.label}`,
        keywords: 'energy spend use',
        run: () => spendWithUndo(res.id, -chip.delta, `Spent ${-chip.delta} ${res.name}`),
      });
    }
    for (const game of live)
      for (const code of game.codes ?? []) {
        if (code.redeemed || (code.expiresAt != null && code.expiresAt <= now)) continue;
        out.push({
          id: `code:${game.id}:${code.id}`,
          group: 'Actions',
          label: `Mark ${code.code} redeemed`,
          detail: game.short || game.name,
          keywords: 'code redeem gift',
          run: () =>
            dispatchWithUndo(
              { kind: 'code.redeem', gameId: game.id, codeId: code.id, redeemed: true },
              `${code.code} redeemed`,
            ),
        });
      }
    const targets = sweepTargets(checklist);
    if (targets.length)
      out.push({
        id: 'sweep',
        group: 'Actions',
        label: `Claim all HoYoLAB check-ins (${targets.length})`,
        keywords: 'sweep check in daily hoyolab',
        run: () => void sweepCheckIns(targets),
      });
    return out;
  }, [games, state, now]);

  const nodes = useMemo<PaletteCommand[]>(() => {
    const text = fold(deferred.trim());
    if (text.length < 2) return [];
    const out: PaletteCommand[] = [];
    for (const game of games) {
      const key = presetOf(game);
      const tree = buildGameTree({
        gameId: game.id,
        presetKey: key,
        state: { events, questMarks: state.questMarks, customQuests: state.customQuests, notes: state.notes },
        catalog: key ? catalogs[key]?.quests : null,
        feed: FEED,
        now,
      });
      for (const node of tree.nodesByRef.values()) {
        if (node.kind === 'lane' || !fold(node.title).includes(text)) continue;
        out.push({
          id: `node:${game.id}:${node.ref}`,
          group: 'Backlog',
          label: node.title,
          detail: `${game.short || game.name} · ${node.kind === 'event' ? 'Event' : node.kind === 'part' ? 'Part' : 'Quest'}`,
          run: () => useUI.getState().openBacklog({ gameId: game.id, preset: 'all', focusRef: node.ref }),
        });
        if (out.length >= MAX_NODES) return out;
      }
    }
    return out;
    // presetOf is pure over the game.
  }, [deferred, games, catalogs, events, state.questMarks, state.customQuests, state.notes, now]);

  const entry = useMemo(
    () => (query.trim() ? parseQuickEntry(query, state, now, state.settings.localTz) : null),
    [query, state, now],
  );
  const commands = useMemo(() => {
    const list: PaletteCommand[] = [];
    if (entry)
      list.push({
        id: 'entry',
        group: 'Entry',
        label: entry.kind === 'event' ? `Add ${entry.draft.name}` : entry.label,
        detail: entry.kind === 'event' ? `Ends ${entry.serverTime} · ${entry.localTime}` : undefined,
        run: () => runQuickEntry(entry),
      });
    list.push(...base.filter((command) => matchesCommand(command, query)), ...nodes);
    return list.slice(0, MAX_SHOWN);
  }, [entry, base, nodes, query]);
  const current = Math.min(active, Math.max(0, commands.length - 1));

  const close = () => {
    setQuery('');
    setActive(0);
    onClose();
  };
  const run = (command: PaletteCommand | undefined) => {
    if (!command) return;
    close();
    command.run();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      setActive((current + 1) % Math.max(1, commands.length));
    } else if (event.key === 'ArrowUp') {
      event.preventDefault();
      setActive((current - 1 + commands.length) % Math.max(1, commands.length));
    } else if (event.key === 'Enter') {
      event.preventDefault();
      run(commands[current]);
    }
  };

  return (
    <Sheet open={open} onClose={close} title="Command palette" hideTitle>
      <div className="ws-palette">
        <div className="ws-palette-field">
          <svg
            viewBox="0 0 20 20"
            width="16"
            height="16"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.75"
            strokeLinecap="round"
            aria-hidden
            className="ws-palette-icon"
          >
            <circle cx="9" cy="9" r="5.5" />
            <path d="m13.5 13.5 3.5 3.5" />
          </svg>
          <input
            // A palette opens to be typed into.
            autoFocus
            type="text"
            role="combobox"
            aria-label="Command"
            aria-expanded
            aria-controls={listId}
            aria-autocomplete="list"
            aria-activedescendant={commands[current] ? `${listId}-${current}` : undefined}
            className="ws-palette-input"
            placeholder="Go to, do, or type “Genshin resin 140”"
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={onKeyDown}
          />
        </div>
        <ul id={listId} role="listbox" aria-label="Commands" className="ws-palette-list">
          {commands.map((command, index) => (
            <li
              key={command.id}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === current}
              className="ws-palette-option"
              data-group={command.group}
              onMouseMove={() => setActive(index)}
              onClick={() => run(command)}
            >
              <span className="ws-palette-label">{command.label}</span>
              {command.detail && <span className="ws-palette-detail">{command.detail}</span>}
              <span className="ws-palette-group">{command.group}</span>
            </li>
          ))}
          {commands.length === 0 && (
            <li role="option" aria-selected={false} aria-disabled className="ws-palette-empty">
              Nothing matches.
            </li>
          )}
        </ul>
        <p className="ws-palette-hints say" aria-hidden>
          ↑↓ Navigate · ↵ Run · Esc Close
        </p>
      </div>
    </Sheet>
  );
}

export default CommandPalette;
