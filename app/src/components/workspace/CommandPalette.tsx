import { useDeferredValue, useId, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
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
import { useReducedMotion } from '../../hooks';
import { useUI, type SettingsSection, type Tab } from '../../ui-store';
import { useEvents } from '../../event-status';
import { useQuestCatalogs } from '../../data/quest-catalogs';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { goToToday, openGame } from '../../workspace-navigation';
import { rosterGames } from '../roster';
import { Sheet } from '../Sheet';
import { SearchInput } from '../ui';
import { sweepCheckIns, sweepTargets } from '../today/SweepButton';
import { spendWithUndo } from './GameStrip';

export type PaletteGroup = 'Entry' | 'Places' | 'Games' | 'Actions' | 'Create' | 'Backlog';

export interface PaletteCommand {
  id: string;
  group: PaletteGroup;
  label: string;
  detail?: string;
  /** Other words it answers to. */
  keywords?: string;
  /** Opens another overlay: it runs a frame after the palette has closed, so the palette's focus return never takes it back. */
  overlay?: boolean;
  run: () => void;
}

/** The order the groups are listed in, whatever order they were found in. */
const GROUP_ORDER: readonly PaletteGroup[] = ['Entry', 'Places', 'Games', 'Actions', 'Create', 'Backlog'];
/** How far Page Up and Page Down move. */
const PAGE_ROWS = 5;

const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };
const MAX_SHOWN = 30;
const MAX_NODES = 8;
const PLACES: { tab: Tab; label: string; keywords: string }[] = [
  { tab: 'today', label: 'Today', keywords: 'home steps' },
  { tab: 'backlog', label: 'Backlog', keywords: 'tree quests events' },
  { tab: 'timeline', label: 'Calendar', keywords: 'timeline lanes month' },
  { tab: 'settings', label: 'Settings', keywords: 'preferences options' },
];
/** Settings' sections, by the names Settings shows them under. */
const SETTINGS: { key: SettingsSection; label: string; keywords: string }[] = [
  { key: 'games', label: 'Games', keywords: 'roster add remove edit accounts servers' },
  { key: 'reminders', label: 'Time & reminders', keywords: 'timezone notifications quiet hours alerts' },
  { key: 'appearance', label: 'Appearance', keywords: 'look theme dark light colour color font' },
  { key: 'connections', label: 'Accounts', keywords: 'hoyolab connect login sign in' },
  { key: 'sync', label: 'This device & sync', keywords: 'pc phone cloud lan backup device' },
  { key: 'data', label: 'Data & About', keywords: 'export import backup version update activity about' },
];
const CREATE: { id: string; label: string; keywords: string; open: () => void }[] = [
  {
    id: 'event',
    label: 'New event',
    keywords: 'add banner deadline',
    open: () => useUI.getState().openSheet({ kind: 'event' }),
  },
  {
    id: 'reminder',
    label: 'New reminder',
    keywords: 'add alarm notify',
    open: () => useUI.getState().openSheet({ kind: 'reminder' }),
  },
  {
    id: 'game',
    label: 'Add a game',
    keywords: 'new game account',
    open: () => useUI.getState().openSheet({ kind: 'addGame' }),
  },
  {
    id: 'shortcuts',
    label: 'Keyboard shortcuts',
    keywords: 'keys hotkeys help',
    open: () => useUI.getState().openSheet({ kind: 'shortcuts' }),
  },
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
        run: place.tab === 'today' ? goToToday : () => useUI.getState().setTab(place.tab),
      });
    out.push({
      id: 'place:notes',
      group: 'Places',
      label: 'Go to Notes',
      keywords: 'notes wall memo',
      run: () => useUI.getState().openBacklog({ preset: 'notes' }),
    });
    for (const section of SETTINGS)
      out.push({
        id: `settings:${section.key}`,
        group: 'Places',
        label: `Settings · ${section.label}`,
        keywords: `settings preferences ${section.keywords}`,
        run: () => useUI.getState().openSettings(section.key),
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
        overlay: true,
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
        label: `−${-chip.delta} ${res.name} · ${game.short || game.name}`,
        detail: chip.label,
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
          label: `${code.code} redeemed`,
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
    for (const item of CREATE)
      out.push({
        id: `create:${item.id}`,
        group: 'Create',
        label: item.label,
        keywords: item.keywords,
        overlay: true,
        run: item.open,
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
    // Stable, so each group keeps the order its commands were found in.
    list.sort((a, b) => GROUP_ORDER.indexOf(a.group) - GROUP_ORDER.indexOf(b.group));
    return list.slice(0, MAX_SHOWN);
  }, [entry, base, nodes, query]);
  const current = Math.min(active, Math.max(0, commands.length - 1));
  // One heading per group; each row keeps its place in the flat list the keys move through.
  const groups = useMemo(() => {
    const out: { group: PaletteGroup; rows: { command: PaletteCommand; index: number }[] }[] = [];
    commands.forEach((command, index) => {
      const last = out.at(-1);
      if (last?.group === command.group) last.rows.push({ command, index });
      else out.push({ group: command.group, rows: [{ command, index }] });
    });
    return out;
  }, [commands]);

  // A move made with the keys brings its row into view; a pointer is already over it.
  const reduced = useReducedMotion();
  const keyMove = useRef<{ repeat: boolean } | null>(null);
  useLayoutEffect(() => {
    const move = keyMove.current;
    keyMove.current = null;
    if (!move) return;
    document
      .getElementById(`${listId}-${current}`)
      ?.scrollIntoView?.({ block: 'nearest', behavior: move.repeat || reduced ? 'auto' : 'smooth' });
  }, [current, listId, reduced]);

  const close = () => {
    setQuery('');
    setActive(0);
    onClose();
  };
  const run = (command: PaletteCommand | undefined) => {
    if (!command) return;
    close();
    if (command.overlay) requestAnimationFrame(command.run);
    else command.run();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    // Keys pressed to compose a character belong to the input method.
    if (event.nativeEvent.isComposing || event.keyCode === 229) return;
    if (event.key === 'Enter') {
      event.preventDefault();
      run(commands[current]);
      return;
    }
    const count = commands.length;
    const last = Math.max(0, count - 1);
    const next =
      event.key === 'ArrowDown'
        ? (current + 1) % Math.max(1, count)
        : event.key === 'ArrowUp'
          ? (current - 1 + count) % Math.max(1, count)
          : event.key === 'Home'
            ? 0
            : event.key === 'End'
              ? last
              : event.key === 'PageDown'
                ? Math.min(last, current + PAGE_ROWS)
                : event.key === 'PageUp'
                  ? Math.max(0, current - PAGE_ROWS)
                  : null;
    if (next === null) return;
    event.preventDefault();
    keyMove.current = { repeat: event.repeat };
    setActive(next);
  };

  return (
    <Sheet open={open} onClose={close} title="Command palette" hideTitle>
      <div className="ws-palette">
        <SearchInput
          // A palette opens to be typed into.
          autoFocus
          role="combobox"
          aria-label="Command"
          aria-expanded
          aria-controls={listId}
          aria-autocomplete="list"
          aria-activedescendant={commands[current] ? `${listId}-${current}` : undefined}
          placeholder="Go to, do, or type “Genshin resin 140”"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setActive(0);
          }}
          onKeyDown={onKeyDown}
        />
        <ul id={listId} role="listbox" aria-label="Commands" className="ws-palette-list">
          {groups.map(({ group, rows }) => {
            const headingId = `${listId}-group-${group}`;
            return (
              <li key={group} role="presentation" className="ws-palette-section">
                <div role="presentation" id={headingId} className="ws-palette-heading">
                  {group}
                </div>
                <ul role="group" aria-labelledby={headingId} className="ws-palette-options">
                  {rows.map(({ command, index }) => (
                    <li
                      key={command.id}
                      id={`${listId}-${index}`}
                      role="option"
                      aria-selected={index === current}
                      className="ws-palette-option"
                      data-group={command.group}
                      onMouseMove={() => {
                        keyMove.current = null;
                        setActive(index);
                      }}
                      onClick={() => run(command)}
                    >
                      <span className="ws-palette-label">{command.label}</span>
                      {command.detail && <span className="ws-palette-detail">{command.detail}</span>}
                    </li>
                  ))}
                </ul>
              </li>
            );
          })}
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
