import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from 'react';
import { claimPointer, releasePointer } from './gestures';
import { buzz } from './haptics';

const AXIS_LOCK_PX = 10;
const LONG_PRESS_GRACE_MS = 110;
const LONG_PRESS_DELAY_MS = 420;
const SKIP_LONG_PRESS = 'input, textarea, select, [contenteditable], [data-hold-step]';
/**
 * The hold cue runs from the grace period to the press firing. Set on the held
 * element for its progress animation (wsHoldProgress), so CSS never repeats the timing.
 */
export const HOLD_PROGRESS_VAR = '--hold-progress';

/**
 * Hold-to-repeat stepper: steps once immediately, waits 280ms, then repeats
 * accelerating from 160ms down to 40ms with a crisp haptic tick per repeat.
 */
export function useHoldStep(onStep: (delta: number) => void) {
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const active = useRef(false);
  const [holding, setHolding] = useState(false);
  const stepRef = useRef(onStep);

  useEffect(() => {
    stepRef.current = onStep;
  }, [onStep]);

  const clear = useCallback(() => {
    active.current = false;
    if (timer.current !== undefined) {
      clearTimeout(timer.current);
      timer.current = undefined;
    }
    setHolding(false);
  }, []);

  const start = useCallback(
    (delta: number) => {
      clear();
      active.current = true;
      setHolding(true);
      stepRef.current(delta);
      const tick = (delay: number) => {
        if (!active.current) return;
        buzz('tick');
        stepRef.current(delta);
        timer.current = setTimeout(() => tick(Math.max(40, delay - 20)), delay);
      };
      timer.current = setTimeout(() => tick(160), 280);
    },
    [clear],
  );

  useEffect(() => clear, [clear]);

  return { start, clear, holding };
}

export interface LongPressPoint {
  x: number;
  y: number;
  target: HTMLElement;
}

/**
 * Suppress the trailing synthetic click on `sourceTarget` once a long press has fired
 * so lifting a finger does not activate the underlying row/button, while never
 * blocking clicks inside the portaled ContextMenu.
 */
function swallowNextClick(sourceTarget: HTMLElement, pointerId: number, onLift: () => void): () => void {
  let timer = 0;
  const stop = () => {
    window.removeEventListener('click', block, { capture: true });
    window.removeEventListener('pointerup', onRelease, { capture: true });
    window.removeEventListener('pointercancel', onRelease, { capture: true });
    window.clearTimeout(timer);
    onLift();
  };
  function onRelease(event: PointerEvent) {
    if (event.pointerId !== pointerId) return;
    onLift();
    window.clearTimeout(timer);
    // Synthetic click (if any) lands synchronously or within a frame of pointerup.
    timer = window.setTimeout(stop, 120);
  }
  function block(event: Event) {
    const node = event.target as Element | null;
    if (!node || node.closest('.ws-context-menu') || !sourceTarget.contains(node)) {
      stop();
      return;
    }
    event.stopPropagation();
    event.preventDefault();
    stop();
  }
  window.addEventListener('click', block, { capture: true });
  window.addEventListener('pointerup', onRelease, { capture: true });
  window.addEventListener('pointercancel', onRelease, { capture: true });
  timer = window.setTimeout(stop, 3000);
  return stop;
}

/**
 * Touch/pen long press (~420ms) with subtle hold visual cue after 110ms.
 * Cancels cleanly if the finger moves past 10px so vertical scroll, SwipeRow,
 * useScrub, and useTabSwipe never collide with it.
 */
export function useLongPress({
  onLongPress,
  disabled = false,
  delayMs = LONG_PRESS_DELAY_MS,
  graceMs = LONG_PRESS_GRACE_MS,
}: {
  onLongPress: (point: LongPressPoint) => void;
  disabled?: boolean;
  delayMs?: number;
  graceMs?: number;
}) {
  const callbackRef = useRef(onLongPress);
  useEffect(() => {
    callbackRef.current = onLongPress;
  }, [onLongPress]);
  const [owner] = useState(() => Symbol('long press'));

  const press = useRef<{
    id: number;
    x: number;
    y: number;
    target: HTMLElement;
    graceTimer: ReturnType<typeof setTimeout> | undefined;
    fireTimer: ReturnType<typeof setTimeout> | undefined;
  } | null>(null);

  const cleanupSwallow = useRef<(() => void) | null>(null);

  const cancel = useCallback(() => {
    const state = press.current;
    if (!state) return;
    press.current = null;
    if (state.graceTimer !== undefined) clearTimeout(state.graceTimer);
    if (state.fireTimer !== undefined) clearTimeout(state.fireTimer);
    delete state.target.dataset.holding;
    state.target.style.removeProperty(HOLD_PROGRESS_VAR);
    releasePointer(state.id, owner);
  }, [owner]);

  useEffect(
    () => () => {
      cancel();
      cleanupSwallow.current?.();
      cleanupSwallow.current = null;
    },
    [cancel],
  );

  return {
    onPointerDown: (event: ReactPointerEvent<HTMLElement>) => {
      if (disabled || !event.isPrimary || event.pointerType === 'mouse') return;
      if ((event.target as Element | null)?.closest(SKIP_LONG_PRESS)) return;
      cancel();
      cleanupSwallow.current?.();
      cleanupSwallow.current = null;
      const target = event.currentTarget;
      const pointerId = event.pointerId;
      const x = event.clientX;
      const y = event.clientY;
      const graceTimer = setTimeout(() => {
        if (press.current?.id !== pointerId) return;
        target.style.setProperty(HOLD_PROGRESS_VAR, `${Math.max(0, delayMs - graceMs)}ms`);
        target.dataset.holding = '';
      }, graceMs);
      const fireTimer = setTimeout(() => {
        const current = press.current;
        if (!current || current.id !== pointerId) return;
        press.current = null;
        if (current.graceTimer !== undefined) clearTimeout(current.graceTimer);
        delete target.dataset.holding;
        target.style.removeProperty(HOLD_PROGRESS_VAR);
        // Held until the finger lifts (or the swallow gives up, or this unmounts),
        // so no row swipe or page swipe takes the same pointer as the menu opens.
        claimPointer(pointerId, owner);
        buzz('light');
        cleanupSwallow.current = swallowNextClick(target, pointerId, () => releasePointer(pointerId, owner));
        callbackRef.current({ x: current.x, y: current.y, target });
      }, delayMs);
      press.current = { id: pointerId, x, y, target, graceTimer, fireTimer };
    },
    onPointerMove: (event: ReactPointerEvent<HTMLElement>) => {
      const current = press.current;
      if (!current || event.pointerId !== current.id) return;
      if (Math.hypot(event.clientX - current.x, event.clientY - current.y) > AXIS_LOCK_PX) cancel();
    },
    onPointerUp: (event: ReactPointerEvent<HTMLElement>) => {
      if (press.current?.id === event.pointerId) cancel();
    },
    onPointerCancel: (event: ReactPointerEvent<HTMLElement>) => {
      if (press.current?.id === event.pointerId) cancel();
    },
  };
}
