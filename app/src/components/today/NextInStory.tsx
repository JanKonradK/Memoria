import { useMemo, useRef } from 'react';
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
import { gameInk } from '../../game-color';
import { useGround } from '../../theme';
import { Pill, Row, Tick } from '../primitives';
import { useIdentityColors } from '../roster';
import { useContextMenu } from '../workspace/ContextMenu';
import { handOffRowFocus, useLeavingRows } from './leaving';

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

/** One row per game and part: the key a leaving row keeps while it fades. */
const storyKey = (row: StoryRow) => `${row.game.id}:${row.leaf.ref}`;

function StoryItemRow({
  row,
  several,
  now,
  ink,
  leaving,
  onMark,
}: {
  row: StoryRow;
  several: boolean;
  now: number;
  /** The game's identity ink on this ground, as the rest of Today draws it. */
  ink: string;
  leaving: boolean;
  onMark: (state: QuestState, from: HTMLElement | null) => void;
}) {
  const { game, leaf } = row;
  const left = leaf.deadline != null ? leaf.deadline - now : null;
  const rowRef = useRef<HTMLDivElement>(null);
  const openBacklog = () => useUI.getState().openBacklog({ gameId: game.id, preset: 'all', focusRef: leaf.ref });
  const menu = useContextMenu<HTMLDivElement>(() => ({
    label: leaf.title,
    items: [
      { id: 'done', label: 'Mark done', onSelect: () => onMark('done', rowRef.current) },
      { id: 'partial', label: 'Mark partial', onSelect: () => onMark('partial', rowRef.current) },
      { id: 'skip', label: 'Skip', onSelect: () => onMark('skipped', rowRef.current) },
      { kind: 'separator', id: 'sep' },
      { id: 'open', label: 'Open in Backlog', onSelect: openBacklog },
    ],
  }));
  return (
    <div ref={rowRef} role="listitem" data-leave-row data-leaving={leaving || undefined} inert={leaving || undefined}>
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
            onClick={() => onMark('done', rowRef.current)}
          >
            <Tick color={ink} checked={false} checkEnter="auto" />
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
  const roster = useApp((store) => store.state.games);
  const colors = useIdentityColors(roster);
  const ground = useGround();
  const headingRef = useRef<HTMLHeadingElement>(null);
  const { rows: shown, leave } = useLeavingRows(rows, storyKey);
  if (!shown.length) return null;
  const several = new Set(shown.map(({ row }) => row.game.id)).size > 1;
  return (
    <section className="today-story" aria-labelledby="today-story-heading">
      <div className="today-group-rule">
        <h2 ref={headingRef} id="today-story-heading" className="text-meta font-semibold text-fg-soft">
          Next in story
        </h2>
        <span aria-hidden />
        <span className="numeral text-caption text-muted">{rows.length}</span>
      </div>
      <div role="list" aria-label="Next in story">
        {shown.map(({ row, key, leaving }) => (
          <StoryItemRow
            key={key}
            row={row}
            several={several}
            now={now}
            ink={gameInk({ ...row.game, ...colors[row.game.id] }, ground)}
            leaving={leaving}
            onMark={(state, from) => {
              handOffRowFocus(from, '.today-story-tick', headingRef.current);
              leave(row);
              markStoryLeaf(row, state);
            }}
          />
        ))}
      </div>
    </section>
  );
}
