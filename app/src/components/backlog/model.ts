import {
  flattenVisibleTree,
  presetForGame,
  shortDuration,
  shownEnd,
  type CustomQuest,
  type Game,
  type GameEvent,
  type GameTree,
  type LinkIndex,
  type TreeNode,
} from '@memoria/shared';
import type { BacklogAchMode, BacklogLaneFilter, BacklogPreset } from '../../ui-store';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { fmtDur } from '../../util';
import type { TreeCrumb, TreeListRow } from '../workspace/TreeList';

export type { BacklogAchMode as TreeAchMode, BacklogLaneFilter as LaneFilter, BacklogPreset };

export const BACKLOG_PRESETS: { value: BacklogPreset; label: string }[] = [
  { value: 'all', label: 'Tree' },
  { value: 'ending-soon', label: 'Ending soon' },
  { value: 'deadline', label: 'By deadline' },
  { value: 'achievements', label: 'Achievements' },
  { value: 'notes', label: 'Notes' },
];

export const DAY = 86_400_000;
/** "Ending soon" looks this far ahead. */
export const ENDING_SOON_MS = 14 * DAY;
export const NOT_TODO = new Set<GameEvent['type']>(['banner', 'maintenance', 'livestream']);
export const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };
export const EMPTY: ReadonlySet<string> = new Set();

export const KIND_LABELS: Record<TreeNode['kind'], string> = {
  lane: 'Lane',
  series: 'Series',
  quest: 'Quest',
  part: 'Part',
  event: 'Event',
  custom: 'Your quest',
  group: 'Your group',
};

export const STATUS_LABELS: Record<TreeNode['status'], string> = {
  todo: 'Open',
  partial: 'Started',
  done: 'Done',
  skipped: 'Skipped',
};

const SYNC_HINT_MS = 10 * 60_000;

export interface Selection {
  gameId: string;
  ref: string;
}

export interface RowContext {
  localDevice: string;
  deviceName: (id: string) => string;
  tz: string;
  morning: number;
}

export interface GameView {
  zoomed: { title: string; rows: TreeListRow[]; crumbs: TreeCrumb[] } | null;
  lanes: { lane: TreeNode; rows: TreeListRow[]; open: number }[];
  loose: TreeListRow[];
}

export const presetKeyOf = (game: Game) => game.presetKey ?? presetForGame(game)?.key ?? null;
export const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;
export const isFinished = (status: TreeNode['status']) => status === 'done' || status === 'skipped';
export const findCustomQuest = (customQuests: readonly CustomQuest[], ref: string) =>
  customQuests.find((q) => `my:${q.id}` === ref && !q.deleted);

export function ancestorRefs(tree: GameTree, ref: string): Set<string> {
  const branch = new Set<string>();
  for (let at = tree.nodesByRef.get(ref)?.parentRef; at; at = tree.nodesByRef.get(at)?.parentRef ?? null)
    branch.add(at);
  return branch;
}

export const isTypingIn = (target: EventTarget | null) =>
  target instanceof HTMLElement &&
  (target.isContentEditable ||
    Boolean(target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"]')));

export function deadline(msLeft: number): TreeListRow['deadline'] {
  return {
    label: fmtDur(msLeft),
    ...(msLeft < DAY ? { tone: 'danger' as const } : msLeft < 3 * DAY ? { tone: 'warn' as const } : {}),
  };
}

function syncHint(row: { markedAt?: number; markedDevice?: string }, now: number, ctx?: RowContext) {
  if (!ctx || !row.markedDevice || row.markedAt == null || row.markedDevice === ctx.localDevice) return undefined;
  const age = now - row.markedAt;
  if (age >= SYNC_HINT_MS || age < -60_000) return undefined;
  return `from ${ctx.deviceName(row.markedDevice)} ${shortDuration(Math.max(60_000, age))}`;
}

const achCountsFor = (node: TreeNode | undefined, linkIndex: LinkIndex | null | undefined) =>
  node && linkIndex
    ? ((node.questId ? linkIndex.q[node.questId] : undefined) ?? (node.family ? linkIndex.f[node.family] : undefined))
    : undefined;

type FlatRow = ReturnType<typeof flattenVisibleTree>['rows'][number];

function listRow(
  tree: GameTree,
  row: Omit<FlatRow, 'lane' | 'depth' | 'checkable'>,
  now: number,
  ctx?: RowContext,
  linkIndex?: LinkIndex | null,
  achMode: BacklogAchMode = 'missable',
): TreeListRow {
  const node = tree.nodesByRef.get(row.ref);
  const hint = syncHint(row, now, ctx);
  const linked = achCountsFor(node, linkIndex);
  const achCounts = achMode !== 'off' ? linked : undefined;
  const missableCount = linked && linked[1] > 0 && !isFinished(row.status) ? linked[1] : undefined;
  const achBadge =
    achCounts && achCounts[0] > 0
      ? achCounts[1] > 0 && achMode === 'missable'
        ? `🏆 ${achCounts[0]} · ★${achCounts[1]}`
        : `🏆 ${achCounts[0]}`
      : null;
  const badges = [
    ...(node?.flagship ? ['Main event'] : []),
    ...(achBadge ? [achBadge] : []),
    ...(row.noteCount ? [plural(row.noteCount, 'note', 'notes')] : []),
  ];
  return {
    ref: row.ref,
    kind: row.kind,
    title: row.title,
    indent: row.indent,
    hasChildren: row.hasChildren,
    expanded: row.expanded,
    status: row.status,
    ...(row.derived ? { derived: row.derived } : {}),
    ...(row.hasChildren && row.counts.total > 1 ? { progress: row.counts } : {}),
    ...(node?.kind === 'event' && node.end != null && node.end > now && row.status !== 'done'
      ? { deadline: deadline(Math.max(0, (ctx ? shownEnd(node.end, now, ctx.tz, ctx.morning) : node.end) - now)) }
      : {}),
    ...(badges.length ? { badges } : {}),
    ...(row.lockedBy?.length ? { lockedBy: row.lockedBy } : {}),
    ...(row.related?.length ? { related: row.related } : {}),
    ...(hint ? { syncHint: hint } : {}),
    ...(missableCount ? { missableCount } : {}),
  };
}

function looseRows(
  tree: GameTree,
  expanded: ReadonlySet<string>,
  now: number,
  formerly: (ref: string) => string | undefined,
  ctx?: RowContext,
): TreeListRow[] {
  const rows: TreeListRow[] = [];
  const visit = (node: TreeNode, indent: number) => {
    const open = expanded.has(node.ref);
    const was = indent === 0 ? formerly(node.ref) : undefined;
    const row = listRow(
      tree,
      {
        ...node,
        indent: Math.min(indent, 2),
        hasChildren: node.children.length > 0,
        expanded: open && node.children.length > 0,
        noteCount: node.notes.length,
      },
      now,
      ctx,
    );
    rows.push(was ? { ...row, subtitle: `Formerly under ${was}` } : row);
    if (open) for (const child of node.children) visit(child, indent + 1);
  };
  for (const node of tree.looseEnds) visit(node, 0);
  return rows;
}

export function buildGameView(input: {
  game: Game;
  tree: GameTree;
  linkIndex: LinkIndex | null | undefined;
  expanded: ReadonlySet<string>;
  zoomRef: string | null;
  lane: BacklogLaneFilter;
  search: string;
  hideDone: boolean;
  newOnly: boolean;
  achMode: BacklogAchMode;
  filtering: boolean;
  now: number;
  rowContext: RowContext;
  customQuests: readonly CustomQuest[];
}): GameView {
  const { game, tree, linkIndex, expanded, zoomRef, lane, search, hideDone, newOnly, achMode, filtering, now } = input;
  const only =
    achMode === 'only' && linkIndex ? (node: TreeNode) => Boolean(achCountsFor(node, linkIndex)?.[0]) : undefined;
  const toRow = (row: FlatRow) => listRow(tree, row, now, input.rowContext, linkIndex, achMode);
  const zoomed = zoomRef ? tree.nodesByRef.get(zoomRef) : undefined;
  if (zoomed) {
    const view = flattenVisibleTree(tree, { expanded, zoomRef, hideDone, search, newOnly, now, only });
    return {
      zoomed: {
        title: zoomed.title,
        rows: view.rows.map(toRow),
        crumbs: [
          { ref: null, label: game.short || game.name },
          ...view.breadcrumbs.map((c) => ({ ref: c.ref, label: c.title })),
        ],
      },
      lanes: [],
      loose: [],
    };
  }
  const lanes = tree.lanes
    .filter((item) => lane === 'all' || item.lane === lane)
    .map((item) => {
      const rows = flattenVisibleTree(tree, {
        expanded,
        lane: item.lane,
        hideDone,
        search,
        newOnly,
        now,
        only,
      }).rows.map(toRow);
      const open = filtering
        ? rows.filter((row) => !isFinished(row.status)).length
        : item.counts.total - item.counts.done;
      return { lane: item, rows, open };
    });
  const formerly = (ref: string) => findCustomQuest(input.customQuests, ref)?.parentTitle;
  const loose =
    tree.looseEnds.length > 0 && lane === 'all' ? looseRows(tree, expanded, now, formerly, input.rowContext) : [];
  return { zoomed: null, lanes, loose };
}
