import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { useFlip } from '../../flip';

/** After the pointer leaves the wall, its order holds this long before it may settle. */
const HOLD_RELEASE_MS = 600;

export interface NotesHold {
  /** Focus or the pointer is in the wall, or left it a moment ago. */
  held: boolean;
  bind: {
    onFocusCapture: () => void;
    onBlurCapture: (event: React.FocusEvent<HTMLElement>) => void;
    onPointerEnter: () => void;
    onPointerLeave: () => void;
  };
}

/**
 * Whether the reader is in the wall: focus inside it, or the pointer over it
 * until a moment after it leaves. A wall that re-sorted under the pointer would
 * move the card about to be pressed.
 */
export function useNotesHold(): NotesHold {
  const [focused, setFocused] = useState(false);
  const [pointed, setPointed] = useState(false);
  const release = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(release.current), []);
  const onPointerEnter = useCallback(() => {
    window.clearTimeout(release.current);
    setPointed(true);
  }, []);
  const onPointerLeave = useCallback(() => {
    window.clearTimeout(release.current);
    release.current = window.setTimeout(() => setPointed(false), HOLD_RELEASE_MS);
  }, []);
  const onFocusCapture = useCallback(() => setFocused(true), []);
  const onBlurCapture = useCallback((event: React.FocusEvent<HTMLElement>) => {
    const next = event.relatedTarget as Node | null;
    if (next && event.currentTarget.contains(next)) return;
    setFocused(false);
  }, []);
  return { held: focused || pointed, bind: { onFocusCapture, onBlurCapture, onPointerEnter, onPointerLeave } };
}

/**
 * The items in the order they were drawn in while `frozen`, so a note being
 * written (its edit time bumping it up the sort) stays where it is under the
 * reader. Gone items drop out at once; new ones go in at their place in the
 * live order. A change of `releaseKey` (a pin, a new sort) settles the order
 * to the live one at once, so that change still glides.
 */
export function useFrozenOrder<T>(
  items: readonly T[],
  keyOf: (item: T) => string,
  frozen: boolean,
  releaseKey = '',
): readonly T[] {
  const [snapshot, setSnapshot] = useState<{ keys: readonly string[]; release: string } | null>(null);
  if (!frozen) {
    if (snapshot) setSnapshot(null);
    return items;
  }
  const live = items.map(keyOf);
  const byKey = new Map(items.map((item, index) => [live[index]!, item]));
  const base = snapshot && snapshot.release === releaseKey ? snapshot.keys : live;
  const order = base.filter((key) => byKey.has(key));
  const known = new Set(order);
  live.forEach((key, index) => {
    if (known.has(key)) return;
    order.splice(Math.min(index, order.length), 0, key);
    known.add(key);
  });
  if (
    !snapshot ||
    snapshot.release !== releaseKey ||
    snapshot.keys.length !== order.length ||
    snapshot.keys.some((key, index) => key !== order[index])
  )
    setSnapshot({ keys: order, release: releaseKey });
  return order.map((key) => byKey.get(key)!);
}

/**
 * Cards in columns of their own, dealt left to right in order: a tall card
 * only lengthens its own column, never the row beside it, and a card being
 * written in never jumps to another column as it grows. While a card is being
 * written, or the reader is in the wall, the order holds; when it changes
 * (a pin, a new note, a delete, a sort) the cards glide to their new places.
 */
export function NotesWall({
  items,
  min = 288,
  gap = 16,
  className = '',
  label,
  frozen = false,
  releaseKey,
  hold,
  orderKey,
}: {
  items: { key: string; node: ReactNode }[];
  /** The narrowest a column may be, in CSS pixels. */
  min?: number;
  gap?: number;
  className?: string;
  label?: string;
  /** A card is being written: hold the order as drawn. */
  frozen?: boolean;
  /** Changes when the order must settle even while held (a pin, a sort). */
  releaseKey?: string;
  /** The reader's presence, when the page holds its own order too (notes grouped inside items). */
  hold?: NotesHold;
  /** The notes' order as drawn, when the items are groups of notes rather than notes. */
  orderKey?: string;
}) {
  const own = useNotesHold();
  const presence = hold ?? own;
  const shown = useFrozenOrder(items, (item) => item.key, frozen || presence.held, releaseKey);
  const [columns, setColumns] = useState(1);
  // One ref: the glide reads the cards inside it, the columns measure its width.
  const wallRef = useFlip<HTMLDivElement>(
    '[data-note]',
    (node) => node.dataset.note ?? null,
    `${orderKey ?? shown.map((item) => item.key).join('\n')}|${columns}`,
  );
  useLayoutEffect(() => {
    const node = wallRef.current;
    if (!node) return;
    const measure = () => {
      const width = node.clientWidth;
      setColumns(Math.max(1, Math.floor((width + gap) / (min + gap))));
    };
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    return () => observer.disconnect();
  }, [min, gap, wallRef]);
  const dealt = Array.from({ length: columns }, (_, column) => shown.filter((_, index) => index % columns === column));
  return (
    <div
      ref={wallRef}
      className={`notes-wall ${className}`}
      style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`, gap }}
      role={label ? 'list' : undefined}
      aria-label={label}
      {...presence.bind}
    >
      {dealt.map((column, index) => (
        <div key={index} role={label ? 'none' : undefined} className="notes-wall-column" style={{ gap }}>
          {column.map((item) => (
            <div key={item.key} role={label ? 'listitem' : undefined} className="notes-wall-item">
              {item.node}
            </div>
          ))}
        </div>
      ))}
    </div>
  );
}
