import { useMemo } from 'react';
import {
  nextUnlockedStoryLeaves,
  presetForGame,
  type ActiveFeedLink,
  type Game,
  type GameEvent,
  type QuestState,
  type StoryLeaf,
} from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { getLinkIndex } from '../../data/link-indexes';
import { useQuestCatalogs } from '../../data/quest-catalogs';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { fmtDur } from '../../util';
import { Pill, Row, Tick } from '../primitives';
import { useContextMenu } from '../workspace/ContextMenu';

const presetKeyOf = (game: Game) => game.presetKey ?? presetForGame(game)?.key ?? null;

/** Feed rows that name a quest, by source key: the reward event and the part it pays for. */
const QUEST_LINKS = new Map(
  SEED_EVENTS.flatMap((item) => (item.sourceKey && item.quest ? [[item.sourceKey, item.quest] as const] : [])),
);
const linkOf = (sourceKey: string | undefined) =>
  sourceKey ? (QUEST_LINKS.get(sourceKey) ?? QUEST_LINKS.get(SEED_RENAMED[sourceKey] ?? '')) : undefined;

export interface StoryRow {
  game: Game;
  leaf: StoryLeaf;
}

/**
 * The next part of each story line, per game: one per `requires` chain, plus a
 * part a timed event running now pays for. Unchained pools (trust quests,
 * companion stories, world quests) never come up here.
 */
export function useNextInStory(games: readonly Game[], events: readonly GameEvent[], now: number): StoryRow[] {
  const marks = useApp((store) => store.state.questMarks);
  const live = games.filter((game) => !game.deleted && !game.paused);
  const catalogs = useQuestCatalogs(live.map(presetKeyOf));
  return useMemo(() => {
    const rows: StoryRow[] = [];
    for (const game of live) {
      const key = presetKeyOf(game);
      const catalog = key ? catalogs[key] : undefined;
      if (!catalog?.quests.length) continue;
      const activeFeedEvents: ActiveFeedLink[] = [];
      for (const event of events) {
        const quest = event.gameId === game.id && !event.deleted ? linkOf(event.sourceKey) : undefined;
        if (quest) activeFeedEvents.push({ sourceKey: event.sourceKey!, quest, start: event.start, end: event.end });
      }
      const linkIndex = getLinkIndex(key);
      for (const leaf of nextUnlockedStoryLeaves(catalog.quests, marks, game.id, { now, activeFeedEvents, linkIndex }))
        rows.push({ game, leaf });
    }
    return rows;
    // `live` is rebuilt each render; the games it holds are what matter.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games, catalogs, marks, events, now]);
}

const MARK_LABELS: Record<QuestState, string> = { done: 'done', partial: 'marked partial', skipped: 'skipped' };

function markStoryLeaf(row: StoryRow, state: QuestState): void {
  const undo = useApp.getState().dispatchAction({ kind: 'track.mark', gameId: row.game.id, ref: row.leaf.ref, state });
  if (undo)
    useUI.getState().showUndo(`${row.leaf.title} ${MARK_LABELS[state]}`, () => useApp.getState().dispatchAction(undo));
}

function StoryItemRow({ row, several, now }: { row: StoryRow; several: boolean; now: number }) {
  const { game, leaf } = row;
  const left = leaf.deadline != null ? leaf.deadline - now : null;
  const openBacklog = () => useUI.getState().openBacklog({ gameId: game.id, preset: 'all', focusRef: leaf.ref });
  const menu = useContextMenu<HTMLDivElement>(() => ({
    label: leaf.title,
    items: [
      { id: 'done', label: 'Mark done', onSelect: () => markStoryLeaf(row, 'done') },
      { id: 'partial', label: 'Mark partial', onSelect: () => markStoryLeaf(row, 'partial') },
      { id: 'skip', label: 'Skip', onSelect: () => markStoryLeaf(row, 'skipped') },
      { kind: 'separator', id: 'sep' },
      { id: 'open', label: 'Open in Backlog', onSelect: openBacklog },
    ],
  }));
  return (
    <div role="listitem">
      <Row
        data-story-ref={leaf.ref}
        title={
          leaf.missableCount && leaf.missableCount > 0 ? (
            <>
              <span className="today-story-missable text-warn-fg" data-missable={leaf.missableCount} aria-hidden>
                ★{' '}
              </span>
              {leaf.title}
              <span className="sr-only">, has missable achievement</span>
            </>
          ) : (
            leaf.title
          )
        }
        meta={[several ? game.name : '', leaf.questTitle !== leaf.title ? leaf.questTitle : '']
          .filter(Boolean)
          .join(' · ')}
        onActivate={openBacklog}
        leading={
          <button
            type="button"
            className="today-story-tick"
            aria-label={`Mark ${leaf.title} done`}
            onClick={() => markStoryLeaf(row, 'done')}
          >
            <Tick color={game.color} checked={false} checkEnter="auto" />
          </button>
        }
        trailing={
          left != null && left > 0 ? (
            <Pill variant={left < 86_400_000 ? 'danger' : 'warn'} caps={false} className="numeral">
              {fmtDur(left)}
            </Pill>
          ) : undefined
        }
        {...menu}
      />
    </div>
  );
}

/** Today's short "Next in story": tick a part done, or open it in the Backlog. */
export function NextInStory({ rows, now }: { rows: readonly StoryRow[]; now: number }) {
  if (!rows.length) return null;
  const several = new Set(rows.map((row) => row.game.id)).size > 1;
  return (
    <section className="today-story" aria-labelledby="today-story-heading">
      <div className="today-group-rule">
        <h2 id="today-story-heading" className="text-meta font-semibold text-fg-soft">
          Next in story
        </h2>
        <span aria-hidden />
        <span className="numeral text-caption text-muted">{rows.length}</span>
      </div>
      <div role="list" aria-label="Next in story">
        {rows.map((row) => (
          <StoryItemRow key={`${row.game.id}:${row.leaf.ref}`} row={row} several={several} now={now} />
        ))}
      </div>
    </section>
  );
}
