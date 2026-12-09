import { useDeferredValue, useMemo, useState } from 'react';
import {
  achievementCategory,
  achievementQuestCovered,
  effectiveAchievementStatus,
  isAchievementGame,
  questMarkIndex,
  type CatalogAchievement,
  type Game,
  type QuestLine,
  type QuestState,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { gameInk } from '../../game-color';
import { useGround } from '../../theme';
import { useAchievementCatalogs, type LoadedAchievementCatalog } from '../../data/achievement-catalogs';
import { useQuestCatalogs } from '../../data/quest-catalogs';
import { Meter, Pill, Popover, Row, Section, Tick, Toolbar } from '../primitives';
import { Btn, SearchInput, Select } from '../ui';
import { gameAccountTag, rosterGames, useIdentityColors } from '../roster';
import { useContextMenu, type ContextMenuEntry } from './ContextMenu';
import '../backlog.css';

export interface AchievementsViewProps {
  games: readonly Game[];
  /** The game scope chip's choice; every tracked Genshin, HSR, ZZZ and WuWa account without one. */
  scopedGame?: Game;
  now: number;
  /** Opens Settings › Data & About › Import achievements. */
  onOpenImport?: () => void;
}

const ALL = 'all';
/** A category draws this many rows at first; the rest wait behind "Show N more". */
const ROW_CAP = 60;

const fold = (value: string) =>
  value
    .normalize('NFD')
    .replace(/\p{Diacritic}/gu, '')
    .toLowerCase();

const MARKED: Record<QuestState, string> = { done: 'done', partial: 'partly done', skipped: 'skipped' };

/** Marks one achievement, with Undo. */
function markAchievement(game: Game, ach: CatalogAchievement, next: QuestState | null): void {
  const undo = useApp
    .getState()
    .dispatchAction({ kind: 'track.mark', gameId: game.id, ref: `ach:${ach.id}`, state: next });
  if (undo)
    useUI
      .getState()
      .showUndo(`${ach.title} ${next ? MARKED[next] : 'reopened'}`, () => useApp.getState().dispatchAction(undo));
}

interface ShownAchievement {
  ach: CatalogAchievement;
  status: QuestState | null;
  derived?: 'quest';
  /** The quest that made it done, for `via`. */
  via?: string;
}

interface ShownCategory {
  name: string;
  done: number;
  total: number;
  rows: ShownAchievement[];
}

interface ShownGame {
  game: Game;
  catalog: LoadedAchievementCatalog;
  done: number;
  total: number;
  categories: ShownCategory[];
}

/**
 * The 🏆 Achievements Backlog preset: every bundled achievement of the games
 * in scope, grouped by the game's own categories. Ticks write the account's
 * achievement ledger; an achievement its finished quest grants reads done
 * "via" that quest without a mark of its own.
 */
export function AchievementsView({ games, scopedGame, onOpenImport }: AchievementsViewProps) {
  const roster = useMemo(() => rosterGames(games), [games]);
  const inScope = useMemo(
    () => (scopedGame ? [scopedGame] : roster).filter((game) => !game.deleted && isAchievementGame(game.presetKey)),
    [scopedGame, roster],
  );
  const keys = inScope.map((game) => game.presetKey);
  const catalogs = useAchievementCatalogs(keys);
  const questCatalogs = useQuestCatalogs(keys);
  const ledgers = useApp((store) => store.state.achievementLedgers);
  const questMarks = useApp((store) => store.state.questMarks);
  const colors = useIdentityColors(games);
  const ground = useGround();
  const [query, setQuery] = useState('');
  const needle = fold(useDeferredValue(query).trim());
  const [hideDone, setHideDone] = useState(false);
  const [category, setCategory] = useState(ALL);
  const [opened, setOpened] = useState<Record<string, boolean>>({});
  /** How many rows each category draws, past the first ROW_CAP. */
  const [limits, setLimits] = useState<Record<string, number>>({});

  const categoryNames = useMemo(() => {
    const names = new Set<string>();
    for (const game of inScope) for (const name of catalogs[game.presetKey!]?.categories ?? []) names.add(name);
    return [...names];
  }, [inScope, catalogs]);

  const shown = useMemo(() => {
    const state = { achievementLedgers: ledgers ?? [] };
    const out: ShownGame[] = [];
    for (const game of inScope) {
      const catalog = catalogs[game.presetKey!];
      if (!catalog) continue;
      const marks = questMarkIndex(questMarks ?? [], game.id);
      const lines = new Map<string, QuestLine>(
        (questCatalogs[game.presetKey!]?.lines ?? []).map((line) => [line.id, line]),
      );
      const byCategory = new Map<string, ShownCategory>();
      let done = 0;
      for (const ach of catalog.achievements) {
        const line = ach.quest != null ? lines.get(ach.quest) : undefined;
        const covered = achievementQuestCovered(ach, game.id, marks, line);
        const status = effectiveAchievementStatus(state, game.id, ach, covered);
        const isDone = status.status === 'done';
        if (isDone) done++;
        const name = achievementCategory(catalog, ach);
        const group = byCategory.get(name) ?? { name, done: 0, total: 0, rows: [] };
        group.total++;
        if (isDone) group.done++;
        byCategory.set(name, group);
        if (category !== ALL && name !== category) continue;
        if (hideDone && isDone) continue;
        if (needle && !fold(ach.title).includes(needle) && !fold(name).includes(needle)) continue;
        group.rows.push({ ...status, ach, ...(status.derived && line ? { via: line.title } : {}) });
      }
      out.push({
        game,
        catalog,
        done,
        total: catalog.achievements.length,
        categories: [...byCategory.values()].filter((group) => group.rows.length > 0),
      });
    }
    return out;
  }, [inScope, catalogs, questCatalogs, ledgers, questMarks, category, hideDone, needle]);

  const filtering = Boolean(needle) || category !== ALL;
  const loading = inScope.some((game) => !catalogs[game.presetKey!]);

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <Toolbar
        label="Achievements"
        leading={
          <SearchInput
            containerClassName="backlog-search"
            placeholder="Search achievements"
            aria-label="Search achievements"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
        }
        filters={
          <>
            <Btn
              kind="quiet"
              size="md"
              className="backlog-filter"
              aria-pressed={hideDone}
              onClick={() => setHideDone((value) => !value)}
            >
              Hide done
            </Btn>
            {categoryNames.length > 1 && (
              <Select
                aria-label="Category"
                value={category}
                onChange={(event) => setCategory(event.target.value)}
                className="min-w-40"
              >
                <option value={ALL}>All categories</option>
                {categoryNames.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </Select>
            )}
          </>
        }
        trailing={
          onOpenImport ? (
            <Btn size="sm" onClick={onOpenImport}>
              Import…
            </Btn>
          ) : undefined
        }
      />
      {inScope.length === 0 ? (
        <p className="backlog-empty">
          Achievements are listed for Genshin Impact, Honkai: Star Rail, Zenless Zone Zero and Wuthering Waves.
        </p>
      ) : (
        <>
          {shown.map(({ game, catalog, done, total, categories }) => {
            const ink = gameInk({ ...game, ...(colors[game.id] ?? {}) }, ground);
            const tag = gameAccountTag(game, roster);
            return (
              <Section
                key={game.id}
                title={tag ? `${game.name} · ${tag}` : game.name}
                badge={
                  <span className="ws-section-count numeral">
                    {done}/{total}
                  </span>
                }
              >
                <Meter
                  value={done}
                  max={Math.max(1, total)}
                  color={ink}
                  label={`${game.name} achievements`}
                  valueText={`${done} of ${total} done`}
                />
                {catalog.error ? (
                  <p className="backlog-empty">{catalog.error}</p>
                ) : (
                  catalog.tierAFrom && (
                    <p className="text-meta text-muted">Missables reviewed from v{catalog.tierAFrom} onward</p>
                  )
                )}
                {categories.length === 0 && !catalog.error && (
                  <p className="backlog-empty">{filtering || hideDone ? 'Nothing matches.' : 'No achievements yet.'}</p>
                )}
                {categories.map((group) => {
                  const key = `${game.id}\n${group.name}`;
                  const open = opened[key] ?? filtering;
                  const limit = limits[key] ?? ROW_CAP;
                  const rest = group.rows.length - limit;
                  return (
                    <Section
                      key={key}
                      level={3}
                      collapsible
                      open={open}
                      onOpenChange={(next) => setOpened((current) => ({ ...current, [key]: next }))}
                      title={group.name}
                      badge={
                        <span className="ws-section-count numeral">
                          {group.done}/{group.total}
                        </span>
                      }
                    >
                      {open &&
                        group.rows
                          .slice(0, limit)
                          .map((row) => <AchievementRow key={row.ach.id} game={game} row={row} color={ink} />)}
                      {open && rest > 0 && (
                        <Btn
                          kind="quiet"
                          size="sm"
                          className="ws-ach-more"
                          onClick={() => setLimits((current) => ({ ...current, [key]: limit + ROW_CAP }))}
                        >
                          Show {Math.min(rest, ROW_CAP)} more
                        </Btn>
                      )}
                    </Section>
                  );
                })}
              </Section>
            );
          })}
          {loading && <p className="backlog-empty">Loading achievements…</p>}
        </>
      )}
    </div>
  );
}

function AchievementRow({ game, row, color }: { game: Game; row: ShownAchievement; color: string }) {
  const { ach, status, derived, via } = row;
  const done = status === 'done';
  const [open, setOpen] = useState(false);
  const quest = via ?? 'its quest';
  // Facts read as the second line; Hidden and the reward are facts, not flags.
  const facts = [
    ach.ver ? `v${ach.ver}` : null,
    ach.tip,
    ach.hidden ? 'Hidden' : null,
    ach.reward ? `+${ach.reward}` : null,
  ].filter((fact): fact is string => Boolean(fact));
  const meta = facts.length
    ? facts.map((fact, index) => (
        <span key={fact}>
          {index > 0 && ' · '}
          <span>{fact}</span>
        </span>
      ))
    : undefined;
  // One pill at most, the most pressing: missable, then a mark of its own, then where it came from.
  const pill =
    ach.grant === 'action' ? (
      <span className="ws-tree-missable" data-missable>
        <Pill variant="warn">★ missable</Pill>
      </span>
    ) : status === 'skipped' ? (
      <Pill variant="muted">Skipped</Pill>
    ) : status === 'partial' ? (
      <Pill variant="muted">Partly</Pill>
    ) : derived ? (
      <Pill>via {via ?? 'quest'}</Pill>
    ) : null;
  const act = (run: () => void) => () => {
    setOpen(false);
    run();
  };
  const openQuest = () => {
    if (ach.quest == null) return;
    useUI.getState().openBacklog({
      gameId: game.id,
      preset: 'all',
      focusRef: ach.part != null ? `${ach.quest}|${ach.part}` : ach.quest,
    });
  };
  const menu = useContextMenu<HTMLDivElement>(() => {
    const items: ContextMenuEntry[] = [];
    if (!derived) {
      items.push({
        id: 'done',
        label: done ? 'Reopen' : 'Mark done',
        onSelect: () => markAchievement(game, ach, done ? null : 'done'),
      });
    }
    if (status !== 'partial') {
      items.push({ id: 'partial', label: 'Mark partial', onSelect: () => markAchievement(game, ach, 'partial') });
    }
    if (status !== 'skipped') {
      items.push({ id: 'skip', label: 'Skip', onSelect: () => markAchievement(game, ach, 'skipped') });
    }
    if (ach.quest != null) {
      items.push(
        { kind: 'separator', id: 'sep' },
        { id: 'quest', label: `Open ${via ?? 'linked quest'}`, onSelect: openQuest },
      );
    }
    return { label: ach.title, items };
  });
  return (
    <Row
      density="compact"
      className="ws-ach-row"
      done={done}
      derived={derived}
      data-ach={ach.id}
      data-status={status ?? 'todo'}
      {...menu}
      leading={
        derived ? (
          // Done because its quest is: a hollow tick that explains itself and offers the honest overrides.
          <Popover
            label={`${ach.title}: done via ${quest}`}
            open={open}
            onOpenChange={setOpen}
            trigger={(props) => (
              <button type="button" className="backlog-tick" aria-label={`Done via ${quest}`} {...props}>
                <span className="ws-tree-derived" data-derived-tick>
                  ✓
                </span>
              </button>
            )}
          >
            <div className="flex min-w-0 flex-col gap-2">
              <p className="text-fg">Done via {quest}</p>
              <div className="flex flex-wrap gap-2">
                {ach.quest != null && (
                  <Btn size="sm" onClick={act(openQuest)}>
                    Open {via ?? 'quest'}
                  </Btn>
                )}
                <Btn size="sm" onClick={act(() => markAchievement(game, ach, 'partial'))}>
                  Mark partial
                </Btn>
                <Btn size="sm" onClick={act(() => markAchievement(game, ach, 'skipped'))}>
                  Skip
                </Btn>
              </div>
            </div>
          </Popover>
        ) : (
          <button
            type="button"
            role="checkbox"
            aria-checked={done}
            aria-label={`${ach.title} done`}
            className="backlog-tick"
            onClick={() => markAchievement(game, ach, done ? null : 'done')}
          >
            <Tick color={color} checked={done} fraction={status === 'partial' ? 0.5 : undefined} checkEnter="auto" />
          </button>
        )
      }
      title={ach.title}
      meta={meta}
      trailing={pill ?? undefined}
    />
  );
}
