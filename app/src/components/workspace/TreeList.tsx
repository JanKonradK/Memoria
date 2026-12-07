import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { useMediaQuery } from '../../hooks';
import { Chevron, Pill, Row, ROW_MAX_INDENT, Tick } from '../primitives';
import { useContextMenu, type ContextMenuEntry } from './ContextMenu';

export type TreeRowStatus = 'todo' | 'partial' | 'done' | 'skipped';

/** One visible row of a flattened tree, in the order it is shown. */
export interface TreeListRow {
  ref: string;
  kind: string;
  title: string;
  subtitle?: string;
  /** Depth on screen, 0..2; deeper rows are reached by zooming in. */
  indent: number;
  hasChildren: boolean;
  expanded: boolean;
  status: TreeRowStatus;
  /** Done by a quest, at read time, never by a mark of its own. */
  derived?: 'quest';
  progress?: { done: number; total: number };
  deadline?: { label: string; tone?: 'warn' | 'danger' };
  badges?: string[];
  /** Unfinished prerequisites: a "Needs" pill that jumps to the first. */
  lockedBy?: readonly { ref: string; title: string }[];
  /** The same thing elsewhere in the tree: an event and the quest it links to. */
  related?: readonly { ref: string; title: string; kind: 'event' | 'quest' }[];
  /** A short note that another device ticked this a moment ago ("from Pixel 2m"). */
  syncHint?: string;
  /** Tier A missable achievements linked here: a ★ pill while the row is unfinished, whatever the trophy filter. */
  missableCount?: number;
}

export interface TreeCrumb {
  /** null is the top of the tree. */
  ref: string | null;
  label: string;
}

/** A bonus that is simply on (2× drops): read, never ticked. */
export interface ActiveNowChip {
  id: string;
  label: string;
  detail?: string;
}

export const TREE_ROW_HEIGHT = 44;
export const TREE_PHONE_ROW_HEIGHT = 64;
export const TREE_OVERSCAN = 10;

/** The rows to mount for a scroll position: what is on screen and `overscan` either side. */
export function treeWindow(
  count: number,
  scrollTop: number,
  viewport: number,
  rowHeight = TREE_ROW_HEIGHT,
  overscan = TREE_OVERSCAN,
): { start: number; end: number } {
  if (count === 0) return { start: 0, end: 0 };
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const shown = Math.ceil(viewport / rowHeight) + 1;
  return { start: Math.max(0, first - overscan), end: Math.min(count, first + shown + overscan) };
}

/** Each row's place among its siblings, for assistive tech, which cannot count rows that are not mounted. */
function siblingPositions(rows: readonly TreeListRow[]): Array<{ pos: number; size: number }> {
  // The open sibling group at each depth; a shallower row closes the deeper ones.
  const open: Array<{ size: number }> = [];
  const placed = rows.map((row) => {
    open.length = Math.min(open.length, row.indent + 1);
    while (open.length < row.indent + 1) open.push({ size: 0 });
    const group = open[row.indent]!;
    group.size += 1;
    return { pos: group.size, group };
  });
  return placed.map(({ pos, group }) => ({ pos, size: group.size }));
}

const STATUS_CHECKED = { done: 'true', partial: 'mixed', todo: 'false', skipped: 'false' } as const;

function TreeRowItem({
  row,
  index,
  active,
  selected,
  position,
  rowHeight,
  color,
  phone,
  getRowMenu,
  onActivateRow,
  onOpen,
  onToggleExpand,
  onTick,
  onZoom,
  onJumpRef,
}: {
  row: TreeListRow;
  index: number;
  active: boolean;
  selected: boolean;
  position: { pos: number; size: number };
  rowHeight: number;
  color: string;
  phone: boolean;
  getRowMenu?: (row: TreeListRow) => readonly ContextMenuEntry[] | null;
  onActivateRow: (ref: string) => void;
  onOpen?: (row: TreeListRow) => void;
  onToggleExpand: (row: TreeListRow) => void;
  onTick: (row: TreeListRow) => void;
  onZoom: (ref: string | null) => void;
  onJumpRef?: (ref: string) => void;
}) {
  const done = row.status === 'done';
  const missable = (row.missableCount ?? 0) > 0 && row.status !== 'done' && row.status !== 'skipped';
  const fraction =
    row.status === 'partial'
      ? row.progress && row.progress.total > 0
        ? row.progress.done / row.progress.total
        : 0.5
      : undefined;
  const menu = useContextMenu<HTMLDivElement>(() => {
    const items = getRowMenu?.(row);
    if (!items?.length) return null;
    onActivateRow(row.ref);
    return { label: row.title, items };
  });
  const phoneMetaItems: ReactNode[] = [];
  if (phone) {
    if (row.progress) {
      phoneMetaItems.push(
        <span key="prog" className="ws-tree-progress">
          {row.progress.done}/{row.progress.total}
        </span>,
      );
    }
    if (row.deadline) {
      phoneMetaItems.push(
        <span key="dl" className="ws-tree-meta-dl" data-tone={row.deadline.tone}>
          ends {row.deadline.label}
        </span>,
      );
    }
    if (row.lockedBy?.[0]) {
      phoneMetaItems.push(
        <span
          key="lock"
          data-lock={row.lockedBy[0].ref}
          onClick={(event) => {
            event.stopPropagation();
            onJumpRef?.(row.lockedBy![0]!.ref);
          }}
        >
          Needs {row.lockedBy[0].title}
        </span>,
      );
    }
    if (missable) {
      phoneMetaItems.push(
        <span key="miss" className="ws-tree-meta-warn" data-missable={row.missableCount}>
          ★ missable
        </span>,
      );
    }
    if (row.subtitle) phoneMetaItems.push(<span key="sub">{row.subtitle}</span>);
    if (row.syncHint) {
      phoneMetaItems.push(
        <span key="sync" className="ws-tree-sync" data-sync-hint>
          {row.syncHint}
        </span>,
      );
    }
  }
  return (
    <Row
      role="treeitem"
      data-ref={row.ref}
      data-kind={row.kind}
      data-status={row.status}
      data-selected={selected || undefined}
      data-phone-row={phone || undefined}
      tabIndex={active ? 0 : -1}
      aria-level={row.indent + 1}
      aria-posinset={position.pos}
      aria-setsize={position.size}
      aria-expanded={row.hasChildren ? row.expanded : undefined}
      aria-checked={STATUS_CHECKED[row.status]}
      className="ws-tree-item"
      style={{ height: rowHeight, transform: `translateY(${index * rowHeight}px)` }}
      indent={row.indent}
      done={done}
      derived={row.derived}
      onFocus={() => onActivateRow(row.ref)}
      onClick={() => {
        onActivateRow(row.ref);
        onOpen?.(row);
      }}
      {...menu}
      leading={
        <>
          {(!phone || row.hasChildren) && (
            <span
              className="ws-tree-twisty"
              aria-hidden
              onClick={(event) => {
                if (!row.hasChildren) return;
                event.stopPropagation();
                onToggleExpand(row);
              }}
            >
              {row.hasChildren && <Chevron open={row.expanded} />}
            </span>
          )}
          <span
            className="ws-tree-tick"
            aria-hidden
            onClick={(event) => {
              event.stopPropagation();
              onTick(row);
            }}
          >
            {row.derived === 'quest' && done ? (
              <span className="ws-tree-derived" data-derived-tick>
                ✓
              </span>
            ) : (
              <Tick color={color} checked={done} fraction={fraction} checkEnter="auto" />
            )}
          </span>
        </>
      }
      title={
        <>
          {row.title}
          {row.derived === 'quest' && done && <span className="sr-only">, done by a quest</span>}
          {row.lockedBy?.length ? (
            <span className="sr-only">, needs {row.lockedBy.map((item) => item.title).join(', ')}</span>
          ) : null}
          {missable && <span className="sr-only">, has missable achievement</span>}
        </>
      }
      meta={
        phone ? (
          phoneMetaItems.length > 0 ? (
            <span className="ws-tree-phone-meta">
              {phoneMetaItems.map((item, itemIndex) => (
                <span key={itemIndex} className="ws-tree-phone-meta-part">
                  {itemIndex > 0 && <span aria-hidden> · </span>}
                  {item}
                </span>
              ))}
            </span>
          ) : undefined
        ) : row.subtitle || row.syncHint ? (
          <>
            {row.subtitle}
            {row.syncHint && (
              <span className="ws-tree-sync" data-sync-hint>
                {row.subtitle ? ' ' : ''}· {row.syncHint}
              </span>
            )}
          </>
        ) : undefined
      }
      trailing={
        phone ? (
          row.hasChildren ? (
            <span
              className="ws-tree-zoom"
              data-zoom={row.ref}
              aria-hidden
              onClick={(event) => {
                event.stopPropagation();
                onZoom(row.ref);
              }}
            >
              <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" aria-hidden>
                <path d="M3 8h8m-3-3 3 3-3 3" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
              </svg>
            </span>
          ) : undefined
        ) : (
          <>
            {/* Spans, never buttons: a treeitem holds no controls of its own. The peek has the buttons. */}
            {row.lockedBy?.[0] && (
              <span
                className="ws-tree-chip"
                data-lock={row.lockedBy[0].ref}
                aria-hidden
                onClick={(event) => {
                  event.stopPropagation();
                  onJumpRef?.(row.lockedBy![0]!.ref);
                }}
              >
                <Pill variant="warn">Needs {row.lockedBy[0].title}</Pill>
              </span>
            )}
            {row.related?.[0] && (
              <span
                className="ws-tree-chip"
                data-related={row.related[0].ref}
                aria-hidden
                onClick={(event) => {
                  event.stopPropagation();
                  onJumpRef?.(row.related![0]!.ref);
                }}
              >
                <Pill variant="muted">↔ {row.related[0].kind === 'event' ? 'Event' : 'Quest'}</Pill>
              </span>
            )}
            {missable && (
              <span className="ws-tree-missable" data-missable={row.missableCount} aria-hidden>
                <Pill variant="warn">★ missable</Pill>
              </span>
            )}
            {row.badges?.map((badge) => (
              <Pill key={badge}>{badge}</Pill>
            ))}
            {row.deadline && <Pill variant={row.deadline.tone ?? 'neutral'}>{row.deadline.label}</Pill>}
            {row.progress && (
              <span className="ws-tree-progress">
                {row.progress.done}/{row.progress.total}
              </span>
            )}
            {row.hasChildren && (
              <span
                className="ws-tree-zoom"
                data-zoom={row.ref}
                aria-hidden
                onClick={(event) => {
                  event.stopPropagation();
                  onZoom(row.ref);
                }}
              >
                <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" aria-hidden>
                  <path d="M3 8h8m-3-3 3 3-3 3" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round" />
                </svg>
              </span>
            )}
          </>
        )
      }
    />
  );
}

/**
 * A long tree as one flat, windowed list: only the rows in view (and ten
 * either side) are in the page, so a 500-node backlog scrolls like a short
 * one. Rows step in 12px a level to two levels; deeper parts open by zooming
 * in, with a breadcrumb trail back out. Arrow keys move, Right opens or zooms,
 * Left closes or climbs, Space ticks, Enter opens.
 */
export function TreeList({
  rows,
  label,
  breadcrumbs = [],
  activeNow = [],
  onTick,
  onToggleExpand,
  onZoom,
  onOpen,
  onJumpRef,
  selectedRef,
  getRowMenu,
  rowHeight = TREE_ROW_HEIGHT,
  overscan = TREE_OVERSCAN,
  viewportHeight = 480,
  color = 'var(--color-accent)',
}: {
  rows: readonly TreeListRow[];
  label: string;
  breadcrumbs?: readonly TreeCrumb[];
  activeNow?: readonly ActiveNowChip[];
  onTick: (row: TreeListRow) => void;
  onToggleExpand: (row: TreeListRow) => void;
  onZoom: (ref: string | null) => void;
  onOpen?: (row: TreeListRow) => void;
  /** Moves to another node (a prerequisite, a related row); the list's own buttons stay out of the tree items. */
  onJumpRef?: (ref: string) => void;
  selectedRef?: string | null;
  getRowMenu?: (row: TreeListRow) => readonly ContextMenuEntry[] | null;
  rowHeight?: number;
  overscan?: number;
  /** The list's height when it cannot measure its own (a first render, a test). */
  viewportHeight?: number;
  color?: string;
}) {
  const phone = useMediaQuery('(max-width: 767px)');
  const effectiveRowHeight = phone ? Math.max(rowHeight, TREE_PHONE_ROW_HEIGHT) : rowHeight;
  const viewportRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [measured, setMeasured] = useState(0);
  const [pageRange, setPageRange] = useState<{ start: number; end: number }>(() =>
    treeWindow(rows.length, 0, viewportHeight, effectiveRowHeight, Math.min(overscan, 6)),
  );
  const [activeRef, setActiveRef] = useState<string | null>(null);
  const focusPending = useRef(false);
  const positions = useMemo(() => siblingPositions(rows), [rows]);
  const total = rows.length * effectiveRowHeight;
  const height = Math.min(total, viewportHeight);
  const viewport = measured || height;
  const desktopRange = treeWindow(rows.length, scrollTop, viewport, effectiveRowHeight, overscan);
  const rawRange = phone ? pageRange : desktopRange;
  const start = Math.min(rawRange.start, rows.length);
  const end = Math.min(rawRange.end, rows.length);
  const activeIndex = Math.max(
    0,
    rows.findIndex((row) => row.ref === activeRef),
  );

  const computePageRange = useCallback(() => {
    const element = viewportRef.current;
    if (!element) return;
    if (rows.length === 0) {
      setPageRange((prev) => (prev.start === 0 && prev.end === 0 ? prev : { start: 0, end: 0 }));
      return;
    }
    const rect = element.getBoundingClientRect();
    const vh = window.innerHeight || viewportHeight;
    const phoneOverscan = Math.min(overscan, 6);
    const pad = phoneOverscan * effectiveRowHeight;
    const next =
      rect.bottom < -pad || rect.top > vh + pad
        ? { start: 0, end: 0 }
        : treeWindow(
            rows.length,
            Math.max(0, -rect.top),
            Math.max(effectiveRowHeight, Math.min(total, vh - rect.top) - Math.max(0, -rect.top)),
            effectiveRowHeight,
            phoneOverscan,
          );
    setPageRange((prev) => (prev.start === next.start && prev.end === next.end ? prev : next));
  }, [rows.length, viewportHeight, overscan, effectiveRowHeight, total]);

  useLayoutEffect(() => {
    if (!phone) {
      const element = viewportRef.current;
      if (!element || typeof ResizeObserver === 'undefined') return;
      const observer = new ResizeObserver(() => setMeasured(element.clientHeight));
      observer.observe(element);
      return () => observer.disconnect();
    }
    computePageRange();
    let frame = 0;
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        computePageRange();
      });
    };
    window.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule, { passive: true });
    return () => {
      if (frame) cancelAnimationFrame(frame);
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, [phone, computePageRange]);

  // Deep-link / focus jump on phones: scroll the window so the selected row enters the mounted range.
  useEffect(() => {
    if (!phone || !selectedRef) return;
    const idx = rows.findIndex((row) => row.ref === selectedRef);
    const element = viewportRef.current;
    if (idx < 0 || !element) return;
    const rect = element.getBoundingClientRect();
    const rowTop = rect.top + idx * effectiveRowHeight;
    const vh = window.innerHeight || viewportHeight;
    if (rowTop < 80 || rowTop + effectiveRowHeight > vh - 80) {
      window.scrollTo({ top: Math.max(0, window.scrollY + rowTop - vh / 2) });
      computePageRange();
    }
  }, [phone, selectedRef, rows, effectiveRowHeight, viewportHeight, computePageRange]);

  useEffect(() => {
    if (!focusPending.current) return;
    focusPending.current = false;
    const ref = rows[activeIndex]?.ref;
    if (ref == null) return;
    const element = viewportRef.current?.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`);
    element?.focus({ preventScroll: true });
  });

  const moveTo = (index: number) => {
    const row = rows[Math.max(0, Math.min(rows.length - 1, index))];
    const element = viewportRef.current;
    if (!row) return;
    const at = rows.indexOf(row) * effectiveRowHeight;
    if (element) {
      if (phone) {
        const rect = element.getBoundingClientRect();
        const rowTop = rect.top + at;
        const vh = window.innerHeight || viewportHeight;
        if (rowTop < 100) window.scrollBy(0, rowTop - 120);
        else if (rowTop + effectiveRowHeight > vh - 80) window.scrollBy(0, rowTop + effectiveRowHeight - (vh - 100));
        computePageRange();
      } else {
        let next = element.scrollTop;
        if (at < next) next = at;
        else if (at + effectiveRowHeight > next + viewport) next = at + effectiveRowHeight - viewport;
        if (next !== element.scrollTop) {
          element.scrollTop = next;
          setScrollTop(next);
        }
      }
    }
    focusPending.current = true;
    setActiveRef(row.ref);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const row = rows[activeIndex];
    if (!row || event.altKey || event.ctrlKey || event.metaKey) return;
    if ((event.target as Element).closest('button')) return;
    const handled = () => event.preventDefault();
    switch (event.key) {
      case 'ArrowDown':
        handled();
        moveTo(activeIndex + 1);
        break;
      case 'ArrowUp':
        handled();
        moveTo(activeIndex - 1);
        break;
      case 'Home':
        handled();
        moveTo(0);
        break;
      case 'End':
        handled();
        moveTo(rows.length - 1);
        break;
      case 'ArrowRight':
        handled();
        if (!row.hasChildren) break;
        if (!row.expanded) onToggleExpand(row);
        else if (row.indent >= ROW_MAX_INDENT) onZoom(row.ref);
        else moveTo(activeIndex + 1);
        break;
      case 'ArrowLeft': {
        handled();
        if (row.hasChildren && row.expanded) {
          onToggleExpand(row);
          break;
        }
        for (let index = activeIndex - 1; index >= 0; index -= 1) {
          if (rows[index]!.indent < row.indent) {
            moveTo(index);
            break;
          }
        }
        break;
      }
      case ' ':
        handled();
        onTick(row);
        break;
      case 'Enter':
        if (!onOpen) break;
        handled();
        onOpen(row);
        break;
    }
  };

  return (
    <div className="ws-tree">
      {breadcrumbs.length > 0 && (
        <nav aria-label="Breadcrumb" className="ws-crumbs">
          <ol>
            {breadcrumbs.map((crumb, index) => (
              <li key={crumb.ref ?? 'top'}>
                {index === breadcrumbs.length - 1 ? (
                  <span aria-current="location">{crumb.label}</span>
                ) : (
                  <button type="button" onClick={() => onZoom(crumb.ref)}>
                    {crumb.label}
                  </button>
                )}
              </li>
            ))}
          </ol>
        </nav>
      )}
      {activeNow.length > 0 && (
        <ul aria-label="Active now" className="ws-active-now">
          {activeNow.map((chip) => (
            <li key={chip.id} className="ws-active-chip">
              <b>{chip.label}</b>
              {chip.detail && <span>{chip.detail}</span>}
            </li>
          ))}
        </ul>
      )}
      <div
        ref={viewportRef}
        role="tree"
        aria-label={label}
        className="ws-tree-viewport"
        data-page-scroll={phone || undefined}
        style={phone ? undefined : { height }}
        onScroll={phone ? undefined : (event) => setScrollTop(event.currentTarget.scrollTop)}
        onKeyDown={onKeyDown}
      >
        <div className="ws-tree-space" style={{ height: total }}>
          {rows.slice(start, end).map((row, offset) => {
            const index = start + offset;
            return (
              <TreeRowItem
                key={row.ref}
                row={row}
                index={index}
                active={index === activeIndex}
                selected={row.ref === selectedRef}
                position={positions[index]!}
                rowHeight={effectiveRowHeight}
                color={color}
                phone={phone}
                getRowMenu={getRowMenu}
                onActivateRow={setActiveRef}
                onOpen={onOpen}
                onToggleExpand={onToggleExpand}
                onTick={onTick}
                onZoom={onZoom}
                onJumpRef={onJumpRef}
              />
            );
          })}
        </div>
      </div>
    </div>
  );
}
