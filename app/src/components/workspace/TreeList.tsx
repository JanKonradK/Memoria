import {
  memo,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from 'react';
import { prefersReducedMotion } from '../../flip';
import { useMediaQuery } from '../../hooks';
import { cssEasing, duration, easing } from '../../motion';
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
export const TREE_PHONE_ROW_HEIGHT = 56;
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

/** More rows than this changing place at once is a new view, not an expand: they jump. */
const FLIP_MAX_CHANGED = 40;
/** New children fade in one after another, the last of them no later than this many steps. */
const FLIP_MAX_STAGGER = 6;

/** The rows to mount, in order: the window, plus the active row wherever it is, so Tab always has a stop. */
function mountedIndexes(start: number, end: number, activeIndex: number, count: number): number[] {
  const out: number[] = [];
  if (activeIndex < start && activeIndex < count) out.push(activeIndex);
  for (let index = start; index < end; index += 1) out.push(index);
  if (activeIndex >= end && activeIndex < count) out.push(activeIndex);
  return out;
}

const TreeRowItem = memo(function TreeRowItem({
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
  onZoom: (ref: string | null, focusRef?: string) => void;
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
      phoneMetaItems.push(<span key="lock">Needs earlier act</span>);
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
      // `translate`, not `transform`: an expand's glide animates `transform` on top of the row's place.
      style={{ height: rowHeight, translate: `0 ${index * rowHeight}px` }}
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
});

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
  focusRef,
  onFocusHandled,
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
  /** Zooms to a branch (null: the top). `focusRef` is the row to focus once the new view is drawn. */
  onZoom: (ref: string | null, focusRef?: string) => void;
  onOpen?: (row: TreeListRow) => void;
  /** Moves to another node (a prerequisite, a related row); the list's own buttons stay out of the tree items. */
  onJumpRef?: (ref: string) => void;
  selectedRef?: string | null;
  /**
   * A row to take focus when it is in this list: the zoom root just climbed out
   * of, focused in the view that replaced it. `onFocusHandled` runs once it is.
   */
  focusRef?: string | null;
  onFocusHandled?: () => void;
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
  // Desktop scrolls inside the list: only the window is state, set at most once a frame.
  const [scrollRange, setScrollRange] = useState<{ start: number; end: number }>(() =>
    treeWindow(rows.length, 0, viewportHeight, effectiveRowHeight, overscan),
  );
  const rawRange = phone ? pageRange : scrollRange;
  const start = Math.min(rawRange.start, rows.length);
  const end = Math.min(rawRange.end, rows.length);
  const activeIndex = Math.max(
    0,
    rows.findIndex((row) => row.ref === activeRef),
  );

  /** The window for where the list is scrolled now; kept as it was when that is the same. */
  const syncScrollRange = useCallback(() => {
    const element = viewportRef.current;
    if (!element) return;
    const next = treeWindow(rows.length, element.scrollTop, viewport, effectiveRowHeight, overscan);
    setScrollRange((prev) => (prev.start === next.start && prev.end === next.end ? prev : next));
  }, [rows.length, viewport, effectiveRowHeight, overscan]);
  // The rows, the height or the row size changed: the window follows before the frame is drawn.
  useLayoutEffect(() => {
    if (!phone) syncScrollRange();
  }, [phone, syncScrollRange]);
  // Expand and collapse glide: rows below slide from where they were, new children fade in.
  // Indexes only, never a layout read: a row's place is its index times the row height.
  const orderKey = useMemo(() => rows.map((row) => row.ref).join('\n'), [rows]);
  const crumbKey = breadcrumbs.map((crumb) => crumb.ref ?? '').join('\n');
  const lastOrder = useRef<{ crumbs: string; index: Map<string, number> } | null>(null);
  useLayoutEffect(() => {
    const index = new Map((orderKey ? orderKey.split('\n') : []).map((ref, at) => [ref, at]));
    const previous = lastOrder.current;
    lastOrder.current = { crumbs: crumbKey, index };
    const element = viewportRef.current;
    // A first draw or another zoom is a new view, not a move.
    if (!previous || previous.crumbs !== crumbKey || !element || prefersReducedMotion()) return;
    const moved: { ref: string; dy: number }[] = [];
    const added: string[] = [];
    for (const [ref, at] of index) {
      const was = previous.index.get(ref);
      if (was === undefined) added.push(ref);
      else if (was !== at) moved.push({ ref, dy: (was - at) * effectiveRowHeight });
    }
    const changed = moved.length + added.length;
    if (changed === 0 || changed > FLIP_MAX_CHANGED) return;
    const nodeOf = (ref: string) => element.querySelector<HTMLElement>(`[data-ref="${CSS.escape(ref)}"]`);
    for (const { ref, dy } of moved) {
      const node = nodeOf(ref);
      // jsdom has no Web Animations API; the rows simply land in their places there.
      if (typeof node?.animate !== 'function') continue;
      node.animate([{ transform: `translateY(${dy}px)` }, { transform: 'none' }], {
        duration: duration[3] * 1000,
        easing: cssEasing(easing.move),
      });
    }
    added.forEach((ref, order) => {
      const node = nodeOf(ref);
      if (typeof node?.animate !== 'function') return;
      node.animate([{ opacity: 0 }, { opacity: 1 }], {
        duration: duration[2] * 1000,
        delay: Math.min(order, FLIP_MAX_STAGGER) * duration.stagger * 1000,
        easing: cssEasing(easing.enter),
        fill: 'backwards',
      });
    });
  }, [orderKey, crumbKey, effectiveRowHeight]);

  const scrollFrame = useRef(0);
  useEffect(() => () => cancelAnimationFrame(scrollFrame.current), []);
  const onScroll = () => {
    if (scrollFrame.current) return;
    scrollFrame.current = requestAnimationFrame(() => {
      scrollFrame.current = 0;
      syncScrollRange();
    });
  };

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
      window.scrollTo({
        top: Math.max(0, window.scrollY + rowTop - vh / 2),
        behavior: prefersReducedMotion() ? 'auto' : 'smooth',
      });
      computePageRange();
    }
  }, [phone, selectedRef, rows, effectiveRowHeight, viewportHeight, computePageRange]);

  // A newly selected row on desktop (a click, a jump, a deep link): scroll the list to it once,
  // when it changes or first appears, and not again until it changes, so a later scroll stays put.
  const placedSelection = useRef<string | null>(null);
  useEffect(() => {
    if (phone || !selectedRef) {
      placedSelection.current = null;
      return;
    }
    if (placedSelection.current === selectedRef) return;
    const idx = rows.findIndex((row) => row.ref === selectedRef);
    const element = viewportRef.current;
    if (idx < 0 || !element) return;
    placedSelection.current = selectedRef;
    const rowTop = idx * effectiveRowHeight;
    const top = element.scrollTop;
    // Written straight to the element: the scroll event's frame derives the window from here.
    if (rowTop < top || rowTop + effectiveRowHeight > top + viewport)
      element.scrollTop = Math.max(0, rowTop - viewport / 2);
    // And the list itself onto the screen, when the row would be off it.
    const onScreen = element.getBoundingClientRect().top + rowTop - element.scrollTop;
    if (onScreen < 0 || onScreen + effectiveRowHeight > (window.innerHeight || viewportHeight)) {
      element.scrollIntoView?.({ block: 'nearest', behavior: prefersReducedMotion() ? 'auto' : 'smooth' });
    }
    setActiveRef(selectedRef);
  }, [phone, selectedRef, rows, effectiveRowHeight, viewport, viewportHeight]);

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
          syncScrollRange();
        }
      }
    }
    focusPending.current = true;
    setActiveRef(row.ref);
  };
  const moveToRef = useRef(moveTo);
  useLayoutEffect(() => {
    moveToRef.current = moveTo;
  });

  // Focus handed over from the view this one replaced (the zoom just climbed out of).
  const handedFocus = useRef<string | null>(null);
  useEffect(() => {
    if (!focusRef) {
      handedFocus.current = null;
      return;
    }
    if (handedFocus.current === focusRef) return;
    const idx = rows.findIndex((row) => row.ref === focusRef);
    if (idx < 0) return;
    handedFocus.current = focusRef;
    moveToRef.current(idx);
    onFocusHandled?.();
  }, [focusRef, rows, onFocusHandled]);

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
        // At the top of a zoomed view: climb out one level, and land on the branch just left.
        if (row.indent === 0 && breadcrumbs.length > 1) {
          onZoom(breadcrumbs.at(-2)!.ref, breadcrumbs.at(-1)!.ref ?? undefined);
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
        onScroll={phone ? undefined : onScroll}
        onKeyDown={onKeyDown}
      >
        <div className="ws-tree-space" style={{ height: total }}>
          {mountedIndexes(start, end, activeIndex, rows.length).map((index) => {
            const row = rows[index]!;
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
