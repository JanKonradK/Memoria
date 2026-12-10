import { useCallback, useMemo } from 'react';
import { isAchievementGame, storyHasAnyMark, type CatalogQuest, type Game, type GameTree } from '@memoria/shared';
import { useApp } from '../../store';
import { useUI } from '../../ui-store';
import { fmtDur } from '../../util';
import { Btn } from '../ui';
import { Section } from '../primitives';
import type { ContextMenuEntry } from '../workspace/ContextMenu';
import { TreeList, type TreeListRow } from '../workspace/TreeList';
import { addCustomNode, deleteCustomNode, markTrackState, moveToStory, openEventSheet } from './actions';
import { CatchUp, QuickAdd, StoryStartCard } from './BacklogPopovers';
import { findCustomQuest, isFinished, presetKeyOf, type GameView } from './model';

interface GameTreeViewProps {
  game: Game;
  tree: GameTree;
  view: GameView;
  catalog?: readonly CatalogQuest[];
  color: string;
  showName: boolean;
  onJumpRef?: (ref: string) => void;
  now: number;
  onTick: (gameId: string, ref: string) => void;
  onToggle: (gameId: string, ref: string) => void;
  onZoom: (gameId: string, ref: string | null, focusRef?: string) => void;
  onOpen: (gameId: string, ref: string) => void;
  selectedRef?: string | null;
  focusRef?: string | null;
  onFocusHandled?: () => void;
}

export function GameTreeView(props: GameTreeViewProps) {
  const { game, tree, view, catalog, color, showName, onJumpRef, now, onTick, onToggle, onZoom, onOpen } = props;
  const gameId = game.id;
  const presetKey = presetKeyOf(game);
  const questMarks = useApp((store) => store.state.questMarks);
  const dismissed = useUI((ui) => ui.storyCatchUpDismissed[gameId] === true);
  const hasCatalog = Boolean(catalog?.length);
  const firstRun = useMemo(
    () => isAchievementGame(presetKey) && hasCatalog && !dismissed && !storyHasAnyMark(catalog!, questMarks, gameId),
    [presetKey, hasCatalog, catalog, dismissed, questMarks, gameId],
  );
  const activeNow = tree.activeNow.map((item) => ({
    id: item.ref,
    label: item.title,
    detail: item.end > now ? `ends in ${fmtDur(item.end - now)}` : undefined,
  }));
  const handleTick = useCallback((row: TreeListRow) => onTick(gameId, row.ref), [onTick, gameId]);
  const handleToggle = useCallback((row: TreeListRow) => onToggle(gameId, row.ref), [onToggle, gameId]);
  const handleZoom = useCallback((ref: string | null, focus?: string) => onZoom(gameId, ref, focus), [onZoom, gameId]);
  const handleOpen = useCallback((row: TreeListRow) => onOpen(gameId, row.ref), [onOpen, gameId]);

  const getRowMenu = useCallback(
    (row: TreeListRow): ContextMenuEntry[] | null => {
      const node = tree.nodesByRef.get(row.ref);
      if (!node) return null;
      const items: ContextMenuEntry[] = [];
      if (node.checkable) {
        items.push({
          id: 'tick',
          label: isFinished(row.status) ? 'Reopen' : 'Mark done',
          onSelect: () => onTick(gameId, row.ref),
        });
      }
      if (node.kind !== 'lane' && node.kind !== 'event' && (node.checkable || row.derived === 'quest')) {
        if (row.status !== 'partial') {
          items.push({
            id: 'partial',
            label: 'Mark partial',
            onSelect: () => markTrackState(gameId, row.ref, node.title, 'partial'),
          });
        }
        if (row.status !== 'skipped') {
          items.push({
            id: 'skip',
            label: 'Skip',
            onSelect: () => markTrackState(gameId, row.ref, node.title, 'skipped'),
          });
        }
      }
      if (row.hasChildren) {
        items.push(
          { id: 'expand', label: row.expanded ? 'Collapse' : 'Expand', onSelect: () => onToggle(gameId, row.ref) },
          { id: 'zoom', label: 'Zoom in', onSelect: () => onZoom(gameId, row.ref) },
        );
      }
      if (node.kind !== 'lane') {
        items.push({ id: 'details', label: 'Open details', onSelect: () => onOpen(gameId, row.ref) });
      }
      if (row.lockedBy?.[0]) {
        const lock = row.lockedBy[0];
        items.push({ id: 'lock', label: `Go to ${lock.title}`, onSelect: () => onJumpRef?.(lock.ref) });
      }
      if (row.related?.[0]) {
        const rel = row.related[0];
        items.push({
          id: 'related',
          label: `Open related ${rel.kind === 'event' ? 'event' : 'quest'}`,
          onSelect: () => onJumpRef?.(rel.ref),
        });
      }
      if (row.ref.startsWith('my:')) {
        const quest = findCustomQuest(useApp.getState().state.customQuests, row.ref);
        if (quest) {
          items.push({ kind: 'separator', id: 'sep-custom' });
          if (quest.parentRef || tree.looseEnds.includes(node)) {
            items.push({ id: 'story', label: 'Move to Story', onSelect: () => moveToStory([row.ref]) });
          }
          items.push({
            id: 'delete',
            label: 'Delete',
            tone: 'danger',
            onSelect: () => deleteCustomNode(quest.id, node.title),
          });
        }
      }
      return items.length ? items : null;
    },
    [tree, gameId, onTick, onToggle, onZoom, onOpen, onJumpRef],
  );

  const handlers = {
    onTick: handleTick,
    onToggleExpand: handleToggle,
    onZoom: handleZoom,
    onOpen: handleOpen,
    onJumpRef,
    selectedRef: props.selectedRef,
    focusRef: props.focusRef,
    onFocusHandled: props.onFocusHandled,
    getRowMenu,
    color,
  };

  const sections = view.zoomed
    ? [
        <TreeList
          key="zoom"
          label={`${view.zoomed.title} in ${game.name}`}
          rows={view.zoomed.rows}
          breadcrumbs={view.zoomed.crumbs}
          {...handlers}
        />,
      ]
    : view.lanes.map(({ lane: item, rows, open }) => {
        const chips = item.lane === 'events' ? activeNow : [];
        const action =
          item.lane === 'story' ? (
            <div className="backlog-lane-actions">
              {hasCatalog && <CatchUp game={game} catalog={catalog!} />}
              <QuickAdd
                label={`Add to Story in ${game.name}`}
                buttonLabel="+ Add"
                placeholder="Quest or task title"
                onAdd={(title) => addCustomNode(gameId, title)}
              />
            </div>
          ) : item.lane === 'events' ? (
            <Btn size="sm" onClick={() => openEventSheet(gameId)}>
              + Event
            </Btn>
          ) : undefined;
        if (!rows.length && !chips.length && !action) return null;
        return (
          <Section
            key={item.ref}
            level={showName ? 3 : 2}
            title={item.title}
            count={open}
            className="backlog-lane"
            action={action}
          >
            {item.lane === 'story' && firstRun && <StoryStartCard game={game} catalog={catalog!} />}
            <TreeList label={`${item.title} in ${game.name}`} rows={rows} activeNow={chips} {...handlers} />
          </Section>
        );
      });

  const loose = view.loose.length > 0 && (
    <Section
      level={showName ? 3 : 2}
      title="Loose ends"
      count={tree.looseEnds.length}
      collapsible
      defaultOpen={false}
      action={
        <Btn size="sm" onClick={() => moveToStory(tree.looseEnds.map((n) => n.ref))}>
          Move all to Story
        </Btn>
      }
    >
      <TreeList label={`Loose ends in ${game.name}`} rows={view.loose} {...handlers} />
    </Section>
  );

  const content = (
    <>
      {sections}
      {loose}
    </>
  );
  return showName ? (
    <Section title={game.name} className="backlog-game">
      {content}
    </Section>
  ) : (
    <div className="backlog-game">{content}</div>
  );
}
