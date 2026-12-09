import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, m } from 'motion/react';
import { useReducedMotion } from '../../hooks';
import { useLongPress } from '../../hold';
import { duration, easing } from '../../motion';
import { focusSilently } from '../ui';

export type ContextMenuEntry =
  | { kind: 'separator'; id?: string }
  | {
      kind?: 'item';
      id: string;
      label: string;
      detail?: string;
      shortcut?: string;
      tone?: 'danger';
      disabled?: boolean;
      checked?: boolean;
      onSelect: () => void;
    };

export interface ContextMenuRequest {
  x: number;
  y: number;
  label: string;
  items: readonly ContextMenuEntry[];
  trigger: HTMLElement | null;
  pointer: 'mouse' | 'touch' | 'keyboard';
}

interface MenuState extends ContextMenuRequest {
  seq: number;
}

const listeners = new Set<() => void>();
let currentMenu: MenuState | null = null;
let nextSeq = 0;
let lastTouchMenuAt = 0;

function notify() {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** Open the app's single context menu at `(x, y)` for the given target. */
export function openContextMenu(request: ContextMenuRequest): void {
  const actionable = request.items.some((entry) => entry.kind !== 'separator' && !entry.disabled);
  if (!actionable) return;
  currentMenu = { ...request, seq: ++nextSeq };
  notify();
}

/** Close the active context menu, optionally returning focus silently to its trigger. */
export function closeContextMenu(restoreFocus = false): void {
  const prev = currentMenu;
  if (!prev) return;
  currentMenu = null;
  notify();
  if (restoreFocus && prev.trigger && prev.trigger.isConnected) {
    requestAnimationFrame(() => {
      if (prev.trigger?.isConnected) focusSilently(prev.trigger);
    });
  }
}

const TEXT_CONTROL = 'input, textarea, select, [contenteditable]';
/** The list a trigger lives in; focus falls back to it when the trigger's row is gone. */
const FOCUS_SCOPE = '[role="tree"], [role="list"], [role="listbox"], [role="grid"], [data-focus-scope]';

/** The rows beside the trigger that a keyboard could land on instead: same role, or other menu triggers. */
function peersOf(scope: Element, trigger: HTMLElement): HTMLElement[] {
  const role = trigger.getAttribute('role');
  const selector = role ? `[role="${role}"]` : trigger.hasAttribute('data-holdable') ? '[data-holdable]' : null;
  return selector ? [...scope.querySelectorAll<HTMLElement>(selector)] : [];
}

/**
 * After an item chosen with the keyboard runs, focus goes back where the menu
 * came from: the trigger, or — when the item removed it — the row now in its
 * place (else the last row), else the list itself. Not when the item moved
 * focus somewhere of its own, such as a sheet.
 */
function restoreAfterSelect(trigger: HTMLElement | null): () => void {
  if (!trigger) return () => {};
  const scope = trigger.closest<HTMLElement>(FOCUS_SCOPE);
  const index = scope ? peersOf(scope, trigger).indexOf(trigger) : -1;
  return () =>
    requestAnimationFrame(() => {
      const active = document.activeElement;
      if (active && active !== document.body && !active.closest('.ws-context-menu')) return;
      if (trigger.isConnected) return focusSilently(trigger);
      if (!scope?.isConnected) return;
      const peers = peersOf(scope, trigger);
      const peer = index >= 0 ? (peers[index] ?? peers.at(-1)) : undefined;
      if (peer) return focusSilently(peer);
      if (!scope.hasAttribute('tabindex')) scope.tabIndex = -1;
      focusSilently(scope);
    });
}

/** Composable context-menu & touch-hold props; preserves any existing handlers passed in. */
export interface ContextMenuComposeHandlers<E extends HTMLElement = HTMLElement> {
  disabled?: boolean;
  onKeyDown?: (event: ReactKeyboardEvent<E>) => void;
  onContextMenu?: (event: ReactMouseEvent<E>) => void;
  onPointerDown?: (event: ReactPointerEvent<E>) => void;
  onPointerMove?: (event: ReactPointerEvent<E>) => void;
  onPointerUp?: (event: ReactPointerEvent<E>) => void;
  onPointerCancel?: (event: ReactPointerEvent<E>) => void;
}

/**
 * Right-click (desktop), Shift+F10 / ContextMenu key (keyboard), and long-press
 * (touch) binding for rows, bars, steps, and rail coins.
 */
export function useContextMenu<E extends HTMLElement = HTMLElement>(
  getMenu: () => { label: string; items: readonly ContextMenuEntry[] } | null,
  compose?: ContextMenuComposeHandlers<E>,
) {
  const menuRef = useRef(getMenu);
  useEffect(() => {
    menuRef.current = getMenu;
  }, [getMenu]);

  const longPress = useLongPress({
    disabled: compose?.disabled,
    onLongPress: ({ x, y, target }) => {
      const spec = menuRef.current();
      if (!spec) return;
      lastTouchMenuAt = Date.now();
      openContextMenu({ ...spec, x, y, trigger: target, pointer: 'touch' });
    },
  });

  return {
    'data-holdable': compose?.disabled ? undefined : '',
    onContextMenu: (event: ReactMouseEvent<E>) => {
      compose?.onContextMenu?.(event);
      if (compose?.disabled || event.defaultPrevented) return;
      if ((event.target as Element | null)?.closest(TEXT_CONTROL)) return;
      const selected = typeof window.getSelection === 'function' ? window.getSelection()?.toString().trim() : '';
      if (selected) return;
      const nativePointerType = (event.nativeEvent as Partial<PointerEvent>).pointerType;
      if (nativePointerType === 'touch' && Date.now() - lastTouchMenuAt < 800) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      if (Date.now() - lastTouchMenuAt < 700) {
        event.preventDefault();
        event.stopPropagation();
        return;
      }
      const spec = menuRef.current();
      if (!spec) return;
      const hasItem = spec.items.some((entry) => entry.kind !== 'separator' && !entry.disabled);
      if (!hasItem) return;
      event.preventDefault();
      event.stopPropagation();
      longPress.onPointerCancel({
        pointerId: (event.nativeEvent as Partial<PointerEvent>).pointerId ?? -1,
      } as ReactPointerEvent<E>);
      openContextMenu({
        ...spec,
        x: event.clientX,
        y: event.clientY,
        trigger: event.currentTarget,
        pointer: nativePointerType === 'touch' ? 'touch' : 'mouse',
      });
    },
    onKeyDown: (event: ReactKeyboardEvent<E>) => {
      compose?.onKeyDown?.(event);
      if (compose?.disabled || event.defaultPrevented) return;
      if (event.key !== 'ContextMenu' && !(event.shiftKey && event.key === 'F10')) return;
      if ((event.target as Element | null)?.closest(TEXT_CONTROL)) return;
      const spec = menuRef.current();
      if (!spec) return;
      const hasItem = spec.items.some((entry) => entry.kind !== 'separator' && !entry.disabled);
      if (!hasItem) return;
      event.preventDefault();
      event.stopPropagation();
      const rect = event.currentTarget.getBoundingClientRect();
      openContextMenu({
        ...spec,
        x: rect.left + Math.min(48, rect.width / 2),
        y: rect.bottom + 4,
        trigger: event.currentTarget,
        pointer: 'keyboard',
      });
    },
    onPointerDown: (event: ReactPointerEvent<E>) => {
      compose?.onPointerDown?.(event);
      longPress.onPointerDown(event);
    },
    onPointerMove: (event: ReactPointerEvent<E>) => {
      compose?.onPointerMove?.(event);
      longPress.onPointerMove(event);
    },
    onPointerUp: (event: ReactPointerEvent<E>) => {
      compose?.onPointerUp?.(event);
      longPress.onPointerUp(event);
    },
    onPointerCancel: (event: ReactPointerEvent<E>) => {
      compose?.onPointerCancel?.(event);
      longPress.onPointerCancel(event);
    },
  };
}

const VIEWPORT_PAD = 8;

function chromeTopPx(): number {
  try {
    const raw = getComputedStyle(document.documentElement).getPropertyValue('--desktop-chrome-h').trim();
    return Number.parseFloat(raw) || 0;
  } catch {
    return 0;
  }
}

function clampPosition(
  menu: MenuState,
  rect: { width: number; height: number },
  viewport: { width: number; height: number },
  topFloor: number,
) {
  const minX = VIEWPORT_PAD;
  const maxX = Math.max(minX, viewport.width - rect.width - VIEWPORT_PAD);
  const preferFlipX = menu.x + rect.width > viewport.width - VIEWPORT_PAD && menu.x - rect.width >= minX;
  const rawX = preferFlipX ? menu.x - rect.width : menu.x;
  const x = Math.min(maxX, Math.max(minX, rawX));

  const minY = topFloor + VIEWPORT_PAD;
  const maxY = Math.max(minY, viewport.height - rect.height - VIEWPORT_PAD);
  const aboveY = menu.y - rect.height - 14;
  const preferAbove =
    menu.pointer === 'touch' ? aboveY >= minY : menu.y + rect.height > viewport.height - VIEWPORT_PAD && aboveY >= minY;
  const rawY = preferAbove ? aboveY : menu.pointer === 'touch' ? menu.y + 12 : menu.y;
  const y = Math.min(maxY, Math.max(minY, rawY));

  const originX = preferFlipX || x < menu.x - rect.width / 2 ? 'right' : 'left';
  const originY = preferAbove || y + rect.height / 2 < menu.y ? 'bottom' : 'top';
  return { x, y, origin: `${originY} ${originX}` };
}

function ContextMenuPanel({ menu }: { menu: MenuState }) {
  const reduced = useReducedMotion();
  const panelRef = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number; origin: string }>(() => ({
    x: menu.x,
    y: menu.y,
    origin: menu.pointer === 'touch' ? 'bottom left' : 'top left',
  }));

  useLayoutEffect(() => {
    const el = panelRef.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const placed = clampPosition(
      menu,
      { width: rect.width || 220, height: rect.height || 180 },
      { width: window.innerWidth, height: window.innerHeight },
      chromeTopPx(),
    );
    setPos(placed);
  }, [menu]);

  useEffect(() => {
    const el = panelRef.current;
    if (!el) return;
    if (menu.pointer === 'keyboard') {
      const first = el.querySelector<HTMLButtonElement>('[role="menuitem"]:not(:disabled)');
      (first ?? el).focus({ preventScroll: true });
    } else {
      el.focus({ preventScroll: true });
    }
  }, [menu]);

  const moveFocus = (delta: number | 'first' | 'last') => {
    const el = panelRef.current;
    if (!el) return;
    const items = [...el.querySelectorAll<HTMLButtonElement>('[role="menuitem"]:not(:disabled)')];
    if (!items.length) return;
    if (delta === 'first') return items[0]!.focus({ preventScroll: true });
    if (delta === 'last') return items.at(-1)!.focus({ preventScroll: true });
    const current = document.activeElement as HTMLButtonElement | null;
    const index = current ? items.indexOf(current) : -1;
    const next =
      index === -1 ? (delta > 0 ? items[0]! : items.at(-1)!) : items[(index + delta + items.length) % items.length]!;
    next.focus({ preventScroll: true });
  };

  return (
    <m.div
      ref={panelRef}
      role="menu"
      aria-label={menu.label}
      tabIndex={-1}
      className="ws-context-menu"
      style={{
        left: pos.x,
        top: pos.y,
        transformOrigin: pos.origin,
      }}
      initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.95 }}
      animate={
        reduced
          ? { opacity: 1, transition: { duration: duration[1] } }
          : { opacity: 1, scale: 1, transition: { duration: duration[1], ease: easing.enter } }
      }
      exit={
        reduced
          ? { opacity: 0, transition: { duration: duration[1] } }
          : { opacity: 0, scale: 0.96, transition: { duration: duration[1], ease: easing.exit } }
      }
      onContextMenu={(event) => event.preventDefault()}
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault();
          event.stopPropagation();
          closeContextMenu(true);
        } else if (event.key === 'Tab') {
          // A menu is not a stop in the page's order: Tab leaves it for the trigger.
          event.preventDefault();
          closeContextMenu(true);
        } else if (event.key === 'ArrowDown') {
          event.preventDefault();
          moveFocus(1);
        } else if (event.key === 'ArrowUp') {
          event.preventDefault();
          moveFocus(-1);
        } else if (event.key === 'Home') {
          event.preventDefault();
          moveFocus('first');
        } else if (event.key === 'End') {
          event.preventDefault();
          moveFocus('last');
        }
      }}
    >
      {menu.items.map((entry, index) => {
        if (entry.kind === 'separator') {
          return <div key={entry.id ?? `sep-${index}`} role="separator" className="ws-context-sep" />;
        }
        return (
          <button
            key={entry.id}
            type="button"
            role="menuitem"
            className="ws-context-item"
            data-tone={entry.tone}
            data-checked={entry.checked || undefined}
            disabled={entry.disabled}
            onPointerMove={(event) => {
              if (document.activeElement !== event.currentTarget) event.currentTarget.focus({ preventScroll: true });
            }}
            onClick={(event) => {
              // detail 0: Enter or Space, not a pointer.
              const keyboard = menu.pointer === 'keyboard' || event.detail === 0;
              const restore = keyboard ? restoreAfterSelect(menu.trigger) : null;
              closeContextMenu(false);
              entry.onSelect();
              restore?.();
            }}
          >
            <span className="ws-context-check" aria-hidden>
              {entry.checked ? '✓' : ''}
            </span>
            <span className="ws-context-label">{entry.label}</span>
            {(entry.detail || entry.shortcut) && (
              <span className="ws-context-meta">{entry.detail ?? entry.shortcut}</span>
            )}
          </button>
        );
      })}
    </m.div>
  );
}

/** App-level context menu host; mounts once alongside ConfirmHost. */
export function ContextMenuHost() {
  const menu = useSyncExternalStore(
    subscribe,
    () => currentMenu,
    () => null,
  );

  useEffect(() => {
    if (!menu) return;
    const onPointerDown = (event: PointerEvent) => {
      const target = event.target as Element | null;
      if (target?.closest('.ws-context-menu')) return;
      closeContextMenu(false);
    };
    const onScroll = (event: Event) => {
      if ((event.target as Element | null)?.closest?.('.ws-context-menu')) return;
      closeContextMenu(false);
    };
    const onDismiss = () => closeContextMenu(false);
    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('scroll', onScroll, { capture: true, passive: true });
    window.addEventListener('resize', onDismiss, { passive: true });
    window.addEventListener('blur', onDismiss);
    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('scroll', onScroll, { capture: true });
      window.removeEventListener('resize', onDismiss);
      window.removeEventListener('blur', onDismiss);
    };
  }, [menu]);

  if (typeof document === 'undefined') return null;

  return createPortal(
    <AnimatePresence>{menu && <ContextMenuPanel key={menu.seq} menu={menu} />}</AnimatePresence>,
    document.body,
  );
}
