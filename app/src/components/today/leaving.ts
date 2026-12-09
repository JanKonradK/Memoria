import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { prefersReducedMotion } from '../../flip';
import { duration } from '../../motion';

/** The check lands (`--dur-1`), then the row fades aside (`--dur-2`); a little past both. */
const LEAVE_MS = (duration[1] + duration[2]) * 1000 + 40;

export interface LeavingRow<T> {
  row: T;
  key: string;
  /** Ticked and on its way out: still drawn, `data-leaving`, gone once the beat ends. */
  leaving: boolean;
}

/**
 * Rows that leave their list on a tick (a story part done, a code redeemed).
 * The store drops the row at once, so Undo is live from the first frame; this
 * keeps drawing it in its old place for one short beat, then lets it go. When
 * Undo brings the row back during the beat, it simply stays.
 */
export function useLeavingRows<T>(rows: readonly T[], keyOf: (row: T) => string) {
  const [leaving, setLeaving] = useState<ReadonlyMap<string, { row: T; index: number }>>(() => new Map());
  const timers = useRef(new Map<string, number>());
  useEffect(() => {
    const pending = timers.current;
    return () => {
      for (const timer of pending.values()) window.clearTimeout(timer);
      pending.clear();
    };
  }, []);

  const settle = useCallback((key: string) => {
    window.clearTimeout(timers.current.get(key));
    timers.current.delete(key);
    setLeaving((current) => {
      if (!current.has(key)) return current;
      const next = new Map(current);
      next.delete(key);
      return next;
    });
  }, []);

  const liveKeys = rows.map(keyOf);
  const liveSet = new Set(liveKeys);
  // Undo during the beat put the row back: it stays, and its timer goes.
  const restored = [...leaving.keys()].filter((key) => liveSet.has(key)).join('\n');
  useEffect(() => {
    if (restored) for (const key of restored.split('\n')) settle(key);
  }, [restored, settle]);

  const leave = (row: T) => {
    const key = keyOf(row);
    const index = liveKeys.indexOf(key);
    if (index === -1) return;
    window.clearTimeout(timers.current.get(key));
    setLeaving((current) => new Map(current).set(key, { row, index }));
    timers.current.set(
      key,
      window.setTimeout(() => settle(key), prefersReducedMotion() ? 0 : LEAVE_MS),
    );
  };

  const shown: LeavingRow<T>[] = rows.map((row) => {
    const key = keyOf(row);
    return { row, key, leaving: leaving.has(key) && !liveSet.has(key) };
  });
  const ghosts = [...leaving.entries()].filter(([key]) => !liveSet.has(key)).sort((a, b) => a[1].index - b[1].index);
  for (const [key, { row, index }] of ghosts) {
    shown.splice(Math.min(index, shown.length), 0, { row, key, leaving: true });
  }
  return { rows: shown, leave };
}

/**
 * Before a row leaves, focus it held moves on: the next row's tick, else the
 * previous row's, else the list's heading (made focusable for the moment).
 */
export function handOffRowFocus(row: Element | null, tick: string, heading: HTMLElement | null): void {
  if (!row || !row.contains(document.activeElement)) return;
  const siblings = [...(row.parentElement?.children ?? [])].filter(
    (node) => node !== row && !node.hasAttribute('data-leaving'),
  );
  const after = siblings.find((node) => node.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_PRECEDING);
  const before = siblings.filter((node) => node.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING).at(-1);
  const target = after?.querySelector<HTMLElement>(tick) ?? before?.querySelector<HTMLElement>(tick) ?? heading;
  if (!target) return;
  if (target === heading && !heading.hasAttribute('tabindex')) heading.tabIndex = -1;
  target.focus({ preventScroll: true });
}

/**
 * Before a notice or the wrap-up card folds away, focus inside it moves on: the
 * next notice's dismiss button, else the first step's first control.
 */
export function handOffNoticeFocus(card: Element | null): void {
  if (!card || !card.contains(document.activeElement)) return;
  const dismissals = [...document.querySelectorAll<HTMLElement>('[data-notice-dismiss]')].filter(
    (button) => !card.contains(button) && !button.closest('[inert], [hidden]'),
  );
  const next =
    dismissals.find((button) => card.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING) ??
    dismissals[0] ??
    document.querySelector<HTMLElement>('[data-step] button');
  next?.focus({ preventScroll: true });
}

/**
 * Marks `ref`'s node `data-page-arriving` while the page's own arrival
 * (page-arrival.ts) runs, and until the Today entrances under it finish, so the
 * two never stack a slide on a fade. The arrival starts in the page frame's
 * layout effect, after this one, so it is looked for once that commit is done.
 */
export function usePageArriving(ref: RefObject<HTMLElement | null>): void {
  useLayoutEffect(() => {
    let live = true;
    queueMicrotask(() => {
      const node = ref.current;
      if (!live || !node || typeof document.getAnimations !== 'function') return;
      const arrival = document.getAnimations().filter((animation) => animation.id === 'page-arrival');
      if (!arrival.length) return;
      node.dataset.pageArriving = '';
      const entrances = node
        .getAnimations({ subtree: true })
        .filter((animation) => (animation as CSSAnimation).animationName === 'orrery-arrive');
      void Promise.allSettled([...arrival, ...entrances].map((animation) => animation.finished)).then(() => {
        if (live) delete node.dataset.pageArriving;
      });
    });
    return () => {
      live = false;
    };
  }, [ref]);
}
