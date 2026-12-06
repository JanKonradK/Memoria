import { useEffect, useState, type FocusEvent, type ReactNode } from 'react';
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
  useEffect(() => {
    if (!open || held || shownMs <= 0) return;
    const timer = setTimeout(onDismiss, shownMs);
    return () => clearTimeout(timer);
  }, [open, held, shownMs, onDismiss, id]);
  return (
    <AnimatePresence>
      {open && (
        <m.div
          key={id ?? 'toast'}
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
      )}
    </AnimatePresence>
  );
}
