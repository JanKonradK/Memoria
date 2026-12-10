import {
  isAchievementGame,
  isTierACovered,
  TIER_A_FROM,
  type CustomQuest,
  type Game,
  type GameEvent,
  type GameTree,
  type LinkIndex,
  type Note,
  type TreeNode,
} from '@memoria/shared';
import { useUI } from '../../ui-store';
import { openGame } from '../../workspace-navigation';
import { fmtDur } from '../../util';
import { Btn } from '../ui';
import { Pill } from '../primitives';
import { addAttachedNote, addCustomNode, deleteCustomNode, moveToStory, openEventSheet } from './actions';
import { DerivedVia, MoveUnder, QuickAdd } from './BacklogPopovers';
import { isFinished, KIND_LABELS, plural, presetKeyOf, STATUS_LABELS } from './model';

function PeekLinks({
  items,
  label,
  onJump,
}: {
  items?: readonly { ref: string; title: string; kind?: string }[];
  label: (item: { ref: string; title: string; kind?: string }) => string;
  onJump?: (ref: string) => void;
}) {
  if (!items?.length) return null;
  return (
    <p className="backlog-peek-links">
      {items.map((item) => (
        <Btn key={item.ref} size="sm" onClick={() => onJump?.(item.ref)}>
          {label(item)}
        </Btn>
      ))}
    </p>
  );
}

export function BacklogPeek(props: {
  game?: Game;
  linkIndex?: LinkIndex | null;
  tree?: GameTree;
  node?: TreeNode;
  note?: Note;
  quest?: CustomQuest;
  events: readonly GameEvent[];
  now: number;
  onTick: () => void;
  onZoom?: () => void;
  onJump?: (ref: string) => void;
}) {
  const { game, linkIndex, tree, node, note, quest, events, now, onTick, onZoom, onJump } = props;
  if (note && !node) {
    return (
      <div className="backlog-peek-body" data-peek="note">
        <h3>{note.title || 'Note'}</h3>
        <p className="backlog-note-body">{note.body}</p>
      </div>
    );
  }
  if (!node) return null;

  const presetKey = game ? presetKeyOf(game) : null;
  const event = node.eventId ? events.find((item) => item.id === node.eventId) : undefined;
  const via = node.derivedFrom ? tree?.nodesByRef.get(node.derivedFrom) : undefined;
  const loose = Boolean(tree?.looseEnds.includes(node));
  const catalogNode =
    (node.kind === 'quest' || node.kind === 'part') && node.questId != null && !node.questId.startsWith('my:');
  const tierA =
    catalogNode && isAchievementGame(presetKey)
      ? (() => {
          const from = linkIndex?.tierAFrom ?? TIER_A_FROM[presetKey];
          const questNode = node.kind === 'part' && node.parentRef ? tree?.nodesByRef.get(node.parentRef) : node;
          return {
            from,
            covered: isTierACovered(questNode?.version ?? null, from),
            missables: linkIndex?.q[node.questId!]?.[1] ?? 0,
          };
        })()
      : null;

  const openEditor = () => {
    if (!game) return;
    if (event) openEventSheet(game.id, event.id);
    else {
      useUI.getState().setGameTab('quests');
      openGame(game.id);
    }
  };

  return (
    <div key={node.ref} className="backlog-peek-body" data-peek={node.ref}>
      <p className="backlog-peek-kind">
        {KIND_LABELS[node.kind]}
        {game && ` · ${game.name}`}
      </p>
      <h3>{node.title}</h3>
      <p>
        <Pill variant={node.status === 'done' ? 'muted' : 'neutral'}>{STATUS_LABELS[node.status]}</Pill>
        {node.counts.total > 1 && (
          <span className="numeral">
            {' '}
            {node.counts.done}/{node.counts.total} done
          </span>
        )}
      </p>
      {via && node.derived === 'quest' ? (
        <div className="backlog-peek-via">
          <DerivedVia gameId={game?.id} node={node} via={via} onJump={onJump} />
        </div>
      ) : via ? (
        <p>Done via {via.title}</p>
      ) : null}
      {tierA && !tierA.covered && (
        <p className="backlog-peek-tier" data-tier-a="unreviewed">
          Missables not reviewed (reviewed from v{tierA.from} onward)
        </p>
      )}
      {tierA?.covered && tierA.missables > 0 && (
        <p className="backlog-peek-missable" data-tier-a="missable">
          <span aria-hidden>★ </span>
          {plural(tierA.missables, 'missable achievement', 'missable achievements')} here, earned by something extra
          along the way
        </p>
      )}
      {loose && quest?.parentTitle && <p data-formerly>Formerly under {quest.parentTitle}</p>}
      <PeekLinks items={node.lockedBy} label={(item) => `Needs ${item.title}`} onJump={onJump} />
      <PeekLinks
        items={node.related}
        label={(item) => `${item.kind === 'event' ? 'Event' : 'Quest'}: ${item.title}`}
        onJump={onJump}
      />
      {node.version && <p>Version {node.version}</p>}
      {event && event.end > now && <p>Ends in {fmtDur(event.end - now)}</p>}
      {event?.reward != null && <p>Pays {event.reward.toLocaleString()} premium currency</p>}
      {node.notes.length > 0 && (
        <ul className="backlog-peek-notes" aria-label="Notes">
          {node.notes.map((item) => (
            <li key={item.id}>{item.title || item.body.split('\n')[0]}</li>
          ))}
        </ul>
      )}
      <div className="backlog-peek-actions">
        {node.checkable && (
          <Btn size="sm" kind="primary" onClick={onTick}>
            {isFinished(node.status) ? 'Reopen' : 'Mark done'}
          </Btn>
        )}
        {onZoom && (
          <Btn size="sm" onClick={onZoom}>
            Zoom in
          </Btn>
        )}
        {game && (
          <Btn size="sm" onClick={openEditor}>
            Open editor
          </Btn>
        )}
      </div>
      {game && node.kind !== 'lane' && (
        <div className="backlog-peek-actions" role="group" aria-label="Add">
          <QuickAdd
            label={`Add a sub-item to ${node.title}`}
            buttonLabel="+ Sub-item"
            placeholder="Sub-item title"
            onAdd={(title) => addCustomNode(game.id, title, node)}
          />
          <QuickAdd
            label={`Add a group to ${node.title}`}
            buttonLabel="+ Group"
            placeholder="Group title"
            onAdd={(title) => addCustomNode(game.id, title, node, 'group')}
          />
          <Btn size="sm" onClick={() => openEventSheet(game.id)}>
            + Event
          </Btn>
          <QuickAdd
            label={`Add a note to ${node.title}`}
            buttonLabel="+ Note"
            placeholder="Note title"
            onAdd={(title) => addAttachedNote(game.id, title, node)}
          />
        </div>
      )}
      {quest && tree && (
        <div className="backlog-peek-actions" role="group" aria-label="Move">
          {quest.parentRef && (
            <Btn size="sm" onClick={() => moveToStory([node.ref])}>
              Move to Story
            </Btn>
          )}
          <MoveUnder tree={tree} node={node} />
          <Btn size="sm" kind="danger" onClick={() => deleteCustomNode(quest.id, node.title)}>
            Delete
          </Btn>
        </div>
      )}
    </div>
  );
}
