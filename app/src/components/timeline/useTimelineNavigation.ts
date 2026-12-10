import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type PointerEvent,
  type TouchEvent,
  type WheelEvent,
} from 'react';
import { claimPointer, releasePointer } from '../../gestures';
import { cssEasing, duration, easing } from '../../motion';
import { useUI } from '../../ui-store';

/** Leftward or rightward travel that counts as a swipe between weeks. */
const SWIPE_PX = 56;
/** Sideways wheel or trackpad travel that moves one week. */
const WHEEL_STEP_PX = 140;
/** After a wheel step, the wheel must rest this long before it can step again, so momentum moves one week. */
const WHEEL_IDLE_MS = 180;
/** How far the board follows a sideways finger before letting go steps the week. */
const PAN_MAX_PX = 96;
const PAN_FOLLOW = 0.55;
/** The week swipe's own claim on a pointer, so it never releases another gesture's. */
const SWIPE_OWNER = Symbol('timeline-week-swipe');

/** Where a typed key is text, not a shortcut. */
function typingInto(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    Boolean(target.closest('input, textarea, select, [contenteditable="true"], [role="textbox"]'))
  );
}

/**
 * Week stepping, keyboard shortcuts (`[`, `]`, `T`), touch swipe/pan,
 * trackpad horizontal wheel momentum, and synchronized arrival animations.
 */
export function useTimelineNavigation(view: string, reducedMotion: boolean) {
  const [weeks, setWeeks] = useState(0);
  const step = useCallback((by: number) => setWeeks((current) => current + by), []);

  const boardRef = useRef<HTMLDivElement>(null);
  const swipe = useRef<{ x: number; y: number; panning: boolean } | null>(null);
  const wheel = useRef({ dx: 0, at: 0, locked: false, timer: 0 });
  // Where a committed drag left the days, so the new week arrives from there, not from a jump.
  const arrivalFrom = useRef<string | null>(null);
  const arrivals = useRef<Animation[]>([]);
  const arrivedWeeks = useRef(weeks);

  useEffect(() => () => window.clearTimeout(wheel.current.timer), []);

  const settlePan = useCallback((board: HTMLElement, stepped: boolean) => {
    if (!('panning' in board.dataset)) return;
    const pan = board.style.getPropertyValue('--tl-pan').trim();
    delete board.dataset.panning;
    board.style.removeProperty('--tl-pan');
    // A step hands its offset to the week's arrival instead of springing back first.
    if (stepped) {
      arrivalFrom.current = pan || null;
      return;
    }
    board.dataset.panRelease = '';
    let timer = 0;
    const clear = (event?: TransitionEvent) => {
      if (event && event.propertyName !== 'translate') return;
      delete board.dataset.panRelease;
      board.removeEventListener('transitionend', clear);
      window.clearTimeout(timer);
    };
    board.addEventListener('transitionend', clear);
    timer = window.setTimeout(clear, duration.base * 1000 + 80);
  }, []);

  // A new week arrives as one: tracks, weekend overlay and maintenance bands slide
  // in together from the side it came from (or from where the finger let go).
  useLayoutEffect(() => {
    const before = arrivedWeeks.current;
    arrivedWeeks.current = weeks;
    const from = arrivalFrom.current;
    arrivalFrom.current = null;
    const board = boardRef.current;
    if (before === weeks || !board || reducedMotion) return;
    for (const running of arrivals.current) running.cancel();
    arrivals.current = [];
    const offset = from ?? `${weeks > before ? 0.75 : -0.75}rem`;
    for (const node of board.querySelectorAll<HTMLElement>('.tl-track, .tl-overlay, .tl-bands')) {
      if (typeof node.animate !== 'function') continue;
      arrivals.current.push(
        node.animate(
          [
            { translate: `${offset} 0`, opacity: 0.25 },
            { translate: 'none', opacity: 1 },
          ],
          { duration: duration[3] * 1000, easing: cssEasing(easing.enter) },
        ),
      );
    }
  }, [weeks, reducedMotion]);

  // Today always brings now back on screen: this week, any half-finished drag
  // let go, and the page back up to the days' ruler even when the dates were
  // already today's and only the page had scrolled away.
  const showToday = useCallback(() => {
    setWeeks(0);
    if (boardRef.current) settlePan(boardRef.current, true);
    if (weeks === 0) arrivalFrom.current = null;
    if (window.scrollY > 0) window.scrollTo({ top: 0, behavior: reducedMotion ? 'auto' : 'smooth' });
  }, [weeks, reducedMotion, settlePan]);

  const showTodayRef = useRef(showToday);
  useEffect(() => {
    showTodayRef.current = showToday;
  });

  // [ and ] step a week, T brings today back: never while typing, with a
  // modifier held, or over a sheet or dialog. Lanes only, where weeks are shown.
  useEffect(() => {
    if (view !== 'lanes') return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || event.defaultPrevented) return;
      if (event.ctrlKey || event.metaKey || event.altKey || event.shiftKey) return;
      const key = event.key.toLowerCase();
      if (key !== '[' && key !== ']' && key !== 't') return;
      if (typingInto(event.target) || useUI.getState().sheet) return;
      if (document.querySelector('[role="dialog"], [role="alertdialog"]')) return;
      event.preventDefault();
      if (key === 't') showTodayRef.current();
      else setWeeks((current) => current + (key === ']' ? 1 : -1));
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [view]);

  const swipeHandlers = {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      if (e.pointerType !== 'mouse' && e.isPrimary) claimPointer(e.pointerId, SWIPE_OWNER);
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => releasePointer(e.pointerId, SWIPE_OWNER),
    onPointerCancel: (e: PointerEvent<HTMLElement>) => releasePointer(e.pointerId, SWIPE_OWNER),
    onTouchStart: (e: TouchEvent<HTMLElement>) => {
      const touch = e.touches[0];
      swipe.current = touch && e.touches.length === 1 ? { x: touch.clientX, y: touch.clientY, panning: false } : null;
    },
    onTouchMove: (e: TouchEvent<HTMLElement>) => {
      const start = swipe.current;
      const touch = e.touches[0];
      const board = boardRef.current;
      if (!start || !touch || !board || reducedMotion) return;
      const dx = touch.clientX - start.x;
      const dy = touch.clientY - start.y;
      // Only a clearly sideways drag moves the days; anything else is the page scrolling.
      if (!start.panning && (Math.abs(dx) < 10 || Math.abs(dx) <= Math.abs(dy) * 1.5)) return;
      start.panning = true;
      board.dataset.panning = '';
      delete board.dataset.panRelease;
      board.style.setProperty('--tl-pan', `${Math.sign(dx) * Math.min(PAN_MAX_PX, Math.abs(dx) * PAN_FOLLOW)}px`);
    },
    onTouchEnd: (e: TouchEvent<HTMLElement>) => {
      const start = swipe.current;
      const touch = e.changedTouches[0];
      const board = boardRef.current;
      swipe.current = null;
      if (!start || !touch || !board) {
        if (board) settlePan(board, false);
        return;
      }
      const dx = touch.clientX - start.x;
      const dy = touch.clientY - start.y;
      const stepped = Math.abs(dx) >= SWIPE_PX && Math.abs(dx) > Math.abs(dy) * 1.5;
      settlePan(board, stepped);
      if (stepped) step(dx < 0 ? 1 : -1);
    },
    onTouchCancel: () => {
      swipe.current = null;
      if (boardRef.current) settlePan(boardRef.current, false);
    },
  };

  const onWheel = useCallback(
    (e: WheelEvent<HTMLElement>) => {
      const state = wheel.current;
      // A trackpad's momentum keeps scrolling after the fingers lift: once a week
      // has stepped, the wheel has to rest before it can step again.
      if (state.locked) {
        window.clearTimeout(state.timer);
        state.timer = window.setTimeout(() => {
          state.locked = false;
          state.dx = 0;
        }, WHEEL_IDLE_MS);
        return;
      }
      if (Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
      if (e.timeStamp - state.at > 400) state.dx = 0;
      state.at = e.timeStamp;
      state.dx += e.deltaX;
      if (Math.abs(state.dx) < WHEEL_STEP_PX) return;
      step(state.dx > 0 ? 1 : -1);
      state.dx = 0;
      state.locked = true;
      state.timer = window.setTimeout(() => {
        state.locked = false;
      }, WHEEL_IDLE_MS);
    },
    [step],
  );

  return { weeks, step, showToday, boardRef, swipeHandlers, onWheel };
}
