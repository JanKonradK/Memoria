import { useEffect, useState, type FocusEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { AnimatePresence, m } from 'motion/react';
import { useReducedMotion } from '../../hooks';
import { duration, easing } from '../../motion';
import { Btn } from '../ui';

/** Rises a little and fades in; transform and opacity only, so it never lays out per frame. */
export const toastMotion = {
  hidden: { opacity: 0, y: 12, scale: 0.98 },
  visible: { opacity: 1, y: 0, scale: 1, transition: { duration: duration.fast, ease: easing.out } },
  exit: { opacity: 0, y: 8, scale: 0.98, transition: { duration: duration.fast, ease: easing.out } },
};

/**
 * The slot a toast stands in, in the app's stack of notices. Unpadded and
 * unclipped while shown, so the toast's shadow and outline show whole; on the
 * way out it folds its height and the 8px gap inside it, so the notices around
 * it close up smoothly instead of jumping.
 */
export const toastSlotMotion = {
  exit: { height: 0, opacity: 0, overflow: 'hidden', transition: { duration: duration[1], ease: easing.exit } },
};

/** The slot around one toast in a stack: spacing lives inside it, so it leaves with it. */
export function ToastSlot({ children }: { children: ReactNode }) {
  return (
    <m.div className="pointer-events-none w-full" exit={toastSlotMotion.exit}>
      <div className="pointer-events-none flex w-full flex-col items-center pt-2 lg:items-end">{children}</div>
    </m.div>
  );
}

const stillMotion = {
  hidden: { opacity: 0 },
  visible: { opacity: 1, transition: { duration: duration.fast } },
  exit: { opacity: 0, transition: { duration: duration.fast } },
};

/**
 * Pointing at a toast or tabbing into it holds it open; it lets go once both
 * the pointer and focus have left.
 */
export function holdWhileUsed(hold: (held: boolean) => void) {
  return {
    onMouseEnter: () => hold(true),
    onMouseLeave: (event: { currentTarget: HTMLElement }) =>
      event.currentTarget.contains(document.activeElement) || hold(false),
    onFocus: () => hold(true),
    onBlur: (event: FocusEvent<HTMLElement>) =>
      event.currentTarget.contains(event.relatedTarget as Node | null) ||
      event.currentTarget.matches(':hover') ||
      hold(false),
  };
}

export interface ToastAction {
  label: string;
  run: () => void;
}

/**
 * A status line with at most one action, most often Undo. It leaves on its
 * own after `duration` unless it is pointed at or focused; the action leaves
 * with it. `id` restarts it for a new message in the same place.
 */
export function Toast({
  open,
  id,
  children,
  action,
  tone,
  duration: shownMs = 6000,
  onDismiss,
}: {
  open: boolean;
  id?: string | number;
  children: ReactNode;
  action?: ToastAction;
  tone?: 'warn' | 'error';
  duration?: number;
  onDismiss: () => void;
}) {
  const reduced = useReducedMotion();
  const [held, setHeld] = useState(false);
  // A new message, or the same one shown again, starts unheld.
  useEffect(() => setHeld(false), [id, open]);
  useEffect(() => {
    if (!open || held || shownMs <= 0) return;
    const timer = setTimeout(onDismiss, shownMs);
    return () => clearTimeout(timer);
  }, [open, held, shownMs, onDismiss, id]);
  // Shown in the app's stack of notices, above the fold and the bottom bar, wherever it was rendered from.
  const host = typeof document === 'undefined' ? null : (document.querySelector('.app-toasts') ?? document.body);
  if (!host) return null;
  return createPortal(
    <AnimatePresence>
      {open && (
        <ToastSlot key={id ?? 'toast'}>
          <m.div
            role={tone === 'error' ? 'alert' : 'status'}
            className="ws-toast"
            data-tone={tone}
            variants={reduced ? stillMotion : toastMotion}
            initial="hidden"
            animate="visible"
            exit="exit"
            {...holdWhileUsed(setHeld)}
          >
            <span className="ws-toast-text">{children}</span>
            {action && (
              <Btn
                size="sm"
                kind="quiet"
                onClick={() => {
                  action.run();
                  setHeld(false);
                  onDismiss();
                }}
              >
                {action.label}
              </Btn>
            )}
          </m.div>
        </ToastSlot>
      )}
    </AnimatePresence>,
    host,
  );
}
