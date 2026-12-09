import * as ToggleGroupPrimitive from '@radix-ui/react-toggle-group';
import { AnimatePresence, m } from 'motion/react';
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type HTMLAttributes,
  type KeyboardEvent,
  type MouseEvent,
  type ReactNode,
  type Ref,
  type SVGProps,
  type TransitionEvent,
} from 'react';
import { useReducedMotion } from '../hooks';
import { duration, easing } from '../motion';
import './workspace/workspace.css';

/** `paused` is `muted` under its older name. */
export type PillVariant = 'neutral' | 'muted' | 'warn' | 'danger' | 'paused';

const PILL_VARIANTS: Record<Exclude<PillVariant, 'paused'>, string> = {
  neutral: 'bg-fill-2 text-muted',
  muted: 'bg-fill-3 text-muted',
  warn: 'bg-warn/10 text-warn-fg',
  danger: 'bg-danger/10 text-danger-fg',
};

/**
 * Compact metadata label shared by task, event, timeline, and paused states.
 *
 * Native `title` tooltips are banned app-wide — the browser leaves them on
 * screen for seconds after the element under the cursor is gone. Use the Radix
 * `Tooltip` from ./ui when a hover hint is genuinely needed.
 */
export function Pill({
  children,
  variant = 'neutral',
  size = 'sm',
  caps = true,
  className = '',
}: {
  children: ReactNode;
  variant?: PillVariant;
  size?: 'sm' | 'md';
  caps?: boolean;
  className?: string;
}) {
  return (
    <span
      className={`shrink-0 rounded-ui-sm font-semibold ${caps ? 'uppercase tracking-wide' : ''} ${
        size === 'sm' ? 'px-1 text-caption' : 'px-2 py-0.5 text-caption'
      } ${PILL_VARIANTS[variant === 'paused' ? 'muted' : variant]} ${className}`}
    >
      {children}
    </span>
  );
}

type IconProps = Omit<SVGProps<SVGSVGElement>, 'children'>;

/** The stroked 16-unit icon frame: --icon-sm square, drawn in --icon-stroke. */
function StrokeIcon({ className = '', style, children, ...props }: IconProps & { children: ReactNode }) {
  return (
    <svg
      viewBox="0 0 16 16"
      aria-hidden
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeLinejoin="round"
      {...props}
      className={`shrink-0 ${className}`}
      style={{ width: 'var(--icon-sm)', height: 'var(--icon-sm)', strokeWidth: 'var(--icon-stroke)', ...style }}
    >
      {children}
    </svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <StrokeIcon {...props}>
      <path d="m3.5 8.5 3 3 6-7" />
    </StrokeIcon>
  );
}

export function CloseIcon(props: IconProps) {
  return (
    <StrokeIcon {...props}>
      <path d="m4.5 4.5 7 7m0-7-7 7" />
    </StrokeIcon>
  );
}

/** Points down; a select or menu trigger rotates it to point up while open. */
export function CaretIcon(props: IconProps) {
  return (
    <StrokeIcon {...props}>
      <path d="m4.5 6.5 3.5 3.5 3.5-3.5" />
    </StrokeIcon>
  );
}

const TICK_CENTER = 10;
const TICK_RADIUS = 9;
const TICK_CIRCUMFERENCE = 2 * Math.PI * TICK_RADIUS;

function pointOnTick(degrees: number): [number, number] {
  const radians = (degrees * Math.PI) / 180;
  return [TICK_CENTER + TICK_RADIUS * Math.cos(radians), TICK_CENTER + TICK_RADIUS * Math.sin(radians)];
}

function sectorPath(index: number, total: number): string {
  const degrees = 360 / total;
  const [x0, y0] = pointOnTick(-90 + index * degrees);
  const [x1, y1] = pointOnTick(-90 + (index + 1) * degrees);
  return `M ${TICK_CENTER} ${TICK_CENTER} L ${x0.toFixed(3)} ${y0.toFixed(3)} A ${TICK_RADIUS} ${TICK_RADIUS} 0 0 1 ${x1.toFixed(3)} ${y1.toFixed(3)} Z`;
}

/**
 * One 20px ring language for binary ticks, timer progress, and segmented counts.
 * The containing button owns the accessible label; this graphic stays decorative.
 */
export function Tick({
  color,
  danger = false,
  checked = false,
  fraction,
  segments,
  sweep = false,
  checkEnter = 'pop',
  onSweepEnd,
  className = '',
}: {
  color: string;
  danger?: boolean;
  checked?: boolean;
  fraction?: number;
  segments?: { current: number; total: number };
  sweep?: boolean;
  /**
   * How the completed face arrives. `none` matters: once the burst has played,
   * the tick must simply BE there. `auto` plays a quiet pop only when transitioning
   * from unchecked to checked after mount, never on initial render or virtualized scroll.
   */
  checkEnter?: 'burst' | 'pop' | 'none' | 'auto';
  onSweepEnd?: () => void;
  className?: string;
}) {
  const reducedMotion = useReducedMotion();
  const [autoEnter, setAutoEnter] = useState<'none' | 'pop'>('none');
  const [autoSweep, setAutoSweep] = useState(false);
  const prevChecked = useRef<boolean | null>(null);
  useEffect(() => {
    if (checkEnter !== 'auto') {
      prevChecked.current = checked;
      setAutoEnter('none');
      setAutoSweep(false);
      return;
    }
    if (prevChecked.current === false && checked) {
      setAutoEnter('pop');
      if (!reducedMotion) setAutoSweep(true);
    } else if (!checked) {
      setAutoEnter('none');
      setAutoSweep(false);
    }
    prevChecked.current = checked;
  }, [checkEnter, checked, reducedMotion]);

  const progress = Math.max(
    0,
    Math.min(1, fraction ?? (segments && segments.total > 0 ? segments.current / segments.total : checked ? 1 : 0)),
  );
  const segmented = segments && segments.total > 1 && segments.total <= 12;
  const progressRing = fraction != null || (segments != null && segments.total > 12);
  // Timer and large-count ticks read their state from the arc, so they never
  // get a check; everything else does the moment it is done.
  const completed = checked && !progressRing;
  const enterMode = checkEnter === 'auto' ? autoEnter : checkEnter;
  const showSweep = sweep || autoSweep;
  const handleSweepEnd = () => {
    setAutoSweep(false);
    onSweepEnd?.();
  };

  return (
    <span
      aria-hidden
      className={`relative flex h-5 w-5 shrink-0 items-center justify-center rounded-ui-full transition group-active:scale-[0.85] ${className}`}
    >
      {/* overflow-visible: the burst deliberately overshoots past the ring, and
          an SVG clips to its viewBox by default. */}
      <svg className="absolute inset-0 overflow-visible" width="20" height="20" viewBox="0 0 20 20">
        {segmented &&
          Array.from({ length: segments.total }, (_, index) => {
            const [x, y] = pointOnTick(-90 + index * (360 / segments.total));
            return (
              <line
                key={`spoke-${index}`}
                x1={TICK_CENTER}
                y1={TICK_CENTER}
                x2={x.toFixed(3)}
                y2={y.toFixed(3)}
                stroke="var(--tick-idle)"
                strokeWidth="var(--tick-spoke-width)"
              />
            );
          })}
        {segmented &&
          Array.from({ length: segments.total }, (_, index) =>
            index < segments.current ? (
              <path
                key={`sector-${index}`}
                d={sectorPath(index, segments.total)}
                fill={color}
                stroke="var(--color-surface-1)"
                strokeWidth="var(--tick-spoke-width)"
              />
            ) : null,
          )}
        {/* The completed face: the filled disc and the check as ONE group, so
            the burst scales them together. Scaling the check alone would throw a
            dark mark onto the dark card at the top of the overshoot, where there
            is no disc under it any more. Drawn for segmented counts too — a
            finished multi-step task earns the same tick as a single one. */}
        {completed && (
          <g className={enterMode === 'none' ? undefined : enterMode === 'burst' ? 'check-burst' : 'check-pop'}>
            <circle cx="10" cy="10" r="9" fill={color} />
            {/* pathLength 1 lets the burst draw the check in one stroke, in step
                with the disc, whatever the path's real length. */}
            <path
              d="M6 10.5L8.8 13.2 14 7"
              pathLength={1}
              className={enterMode === 'burst' ? 'check-stroke' : undefined}
              fill="none"
              stroke="var(--color-surface-0)"
              strokeWidth="2.4"
              strokeLinecap="round"
              strokeLinejoin="round"
            />
          </g>
        )}
        {/* The outline every non-progress tick wears, segmented or not: the ring
            is the shape, and the sectors are drawn inside it. */}
        {!progressRing && (
          <circle
            cx="10"
            cy="10"
            r="9"
            fill="none"
            stroke={checked ? color : danger ? 'var(--color-danger)' : 'var(--tick-idle)'}
            strokeWidth="var(--tick-ring-width)"
          />
        )}
        {progressRing && (
          <>
            <circle cx="10" cy="10" r="9" fill="none" stroke="var(--tick-idle)" strokeWidth="var(--tick-ring-width)" />
            <circle
              cx="10"
              cy="10"
              r="9"
              fill="none"
              stroke={color}
              strokeWidth="var(--tick-progress-width)"
              strokeLinecap="round"
              strokeDasharray={TICK_CIRCUMFERENCE}
              strokeDashoffset={TICK_CIRCUMFERENCE * (1 - progress)}
              transform="rotate(-90 10 10)"
            />
          </>
        )}
      </svg>
      {showSweep && (
        <span className="pointer-events-none absolute inset-0" aria-hidden>
          <span
            className="nova-wave absolute inset-0 rounded-ui-full"
            // The echo wears the game's own colour, like the disc it rings.
            style={{ '--tick-color': color } as CSSProperties}
            // The longest-running piece owns the completion callback, so the
            // sweep state clears exactly once rather than per element.
            onAnimationEnd={handleSweepEnd}
          />
        </span>
      )}
    </span>
  );
}

type ProgressBarProps = Omit<HTMLAttributes<HTMLDivElement>, 'children'> & {
  value: number;
  color: string;
  variant?: 'linear' | 'ring' | 'timeline';
  start?: number;
  size?: number;
  stroke?: number;
  fillStyle?: CSSProperties;
  children?: ReactNode;
};

/** Linear, circular, and timeline progress share clamping, motion, tracks, and tint behavior. */
export function ProgressBar({
  value,
  color,
  variant = 'linear',
  start = 0,
  size = 40,
  stroke = 4,
  fillStyle,
  children,
  className = '',
  style,
  ...props
}: ProgressBarProps) {
  const progress = Math.max(0, Math.min(1, value));

  if (variant === 'ring') {
    const radius = (size - stroke) / 2;
    const circumference = 2 * Math.PI * radius;
    return (
      <div
        {...props}
        className={`relative inline-flex items-center justify-center ${className}`}
        style={{ width: size, height: size, ...style }}
      >
        <svg aria-hidden width={size} height={size} className="-rotate-90">
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke="var(--progress-track)"
            strokeWidth={stroke}
          />
          <circle
            cx={size / 2}
            cy={size / 2}
            r={radius}
            fill="none"
            stroke={color}
            strokeWidth={stroke}
            strokeLinecap="round"
            strokeDasharray={circumference}
            strokeDashoffset={circumference * (1 - progress)}
            className="transition-[stroke-dashoffset] duration-(--dur-4) ease-(--ease-move) motion-reduce:transition-none"
          />
        </svg>
        <div className="absolute inset-0 flex items-center justify-center text-caption font-bold text-fg-soft">
          {children}
        </div>
      </div>
    );
  }

  if (variant === 'timeline') {
    return (
      <div
        {...props}
        className={className}
        style={{ left: `${Math.max(0, Math.min(1, start)) * 100}%`, width: `${progress * 100}%`, ...style }}
      >
        {children}
      </div>
    );
  }

  return (
    <ReactorTube value={progress} tone={color} className={className} style={style} fillStyle={fillStyle} {...props} />
  );
}

type MeterProps = Omit<HTMLAttributes<HTMLDivElement>, 'children'> & {
  value: number;
  max?: number;
  color: string;
  height?: number;
  label?: string;
  valueText?: string;
  variant?: 'linear' | 'ring';
  size?: number;
  stroke?: number;
  fillStyle?: CSSProperties;
  children?: ReactNode;
};

/** One shared meter for linear bars and rings: clamped [0, max], GPU-translated fill, optional ARIA meter semantics. */
export function Meter({
  value,
  max = 1,
  color,
  height = 4,
  label,
  valueText,
  variant = 'linear',
  size = 40,
  stroke = 4,
  fillStyle,
  children,
  className = '',
  style,
  role,
  ...props
}: MeterProps) {
  const safeMax = max > 0 ? max : 1;
  const clamped = Math.max(0, Math.min(safeMax, value));
  const fraction = clamped / safeMax;
  const meterAria =
    label !== undefined || role === 'meter'
      ? {
          role: role ?? 'meter',
          ...(label !== undefined ? { 'aria-label': label } : {}),
          'aria-valuemin': 0,
          'aria-valuemax': safeMax,
          'aria-valuenow': clamped,
          ...(valueText !== undefined ? { 'aria-valuetext': valueText } : {}),
        }
      : role
        ? { role }
        : { 'aria-hidden': 'true' as const };

  if (variant === 'ring') {
    return (
      <ProgressBar
        {...meterAria}
        {...props}
        value={fraction}
        color={color}
        variant="ring"
        size={size}
        stroke={stroke}
        className={className}
        style={style}
      >
        {children}
      </ProgressBar>
    );
  }

  return (
    <div
      {...meterAria}
      {...props}
      data-full={fraction >= 1 || undefined}
      className={`meter relative isolate mt-1.5 overflow-hidden rounded-ui-full bg-fill-3 ${className}`}
      style={{ height, '--meter-ink': color, ...style } as CSSProperties}
    >
      {/* Slid in from the left, not scaled, so its curved end keeps its shape at every level. */}
      <div
        className="meter-fill h-full w-full rounded-ui-full transition-transform duration-(--dur-4) ease-(--ease-move) motion-reduce:transition-none"
        style={{ transform: `translateX(${(fraction - 1) * 100}%)`, background: color, ...fillStyle }}
      />
    </div>
  );
}

/** A flat energy level. Text beside the bar carries the value and status. */
export function ReactorTube({
  value,
  tone,
  height = 4,
  className = '',
  style,
  fillStyle,
  ...props
}: Omit<HTMLAttributes<HTMLDivElement>, 'children'> & {
  value: number;
  tone: string;
  height?: number;
  fillStyle?: CSSProperties;
}) {
  return (
    <Meter
      value={value}
      max={1}
      color={tone}
      height={height}
      className={className}
      style={style}
      fillStyle={fillStyle}
      {...props}
    />
  );
}

/** A nested row steps in 12px a level, and never past two levels, so a 360px screen keeps its words. */
export const ROW_INDENT_PX = 12;
export const ROW_MAX_INDENT = 2;
export const rowIndentPx = (indent = 0): number =>
  Math.max(0, Math.min(ROW_MAX_INDENT, Math.floor(indent))) * ROW_INDENT_PX;

export type RowDensity = 'compact' | 'regular';

type RowProps = Omit<HTMLAttributes<HTMLDivElement>, 'title'> & {
  title: ReactNode;
  /** A second line, or facts after the title: a subtitle, a count, a source. */
  meta?: ReactNode;
  /** A tick, an icon or a disclosure chevron, before the title. */
  leading?: ReactNode;
  /** Pills, a countdown or the row's own controls, at its end. */
  trailing?: ReactNode;
  indent?: number;
  density?: RowDensity;
  done?: boolean;
  /** Done by something else (a quest), never by a mark of its own. */
  derived?: 'quest';
  /** The row's own action, for Enter, Space and a press anywhere that is not one of its controls. */
  onActivate?: () => void;
  ref?: Ref<HTMLDivElement>;
};

const INTERACTIVE = 'button, a[href], input, select, textarea, [role="button"], [role="checkbox"], [role="switch"]';

/**
 * One interactive row for every list: Backlog's tree, a drawer, Settings.
 * 44px tall under a finger, denser under a mouse; a press on a control inside
 * stays with that control.
 */
export function Row({
  title,
  meta,
  leading,
  trailing,
  indent = 0,
  density = 'regular',
  done = false,
  derived,
  onActivate,
  className = '',
  style,
  onKeyDown,
  onClick,
  role,
  tabIndex,
  ref,
  ...props
}: RowProps) {
  const activatable = Boolean(onActivate);
  // Plain rows with leading/trailing buttons split their activation onto the
  // body `<button>` so interactive tick controls are never nested inside `role="button"`.
  const splitActivate = activatable && !role;
  const keyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    onKeyDown?.(event);
    if (event.defaultPrevented || !onActivate || splitActivate || event.target !== event.currentTarget) return;
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onActivate();
    }
  };
  const click = (event: MouseEvent<HTMLDivElement>) => {
    onClick?.(event);
    if (event.defaultPrevented || !onActivate) return;
    const control = (event.target as Element).closest(INTERACTIVE);
    if (control && control !== event.currentTarget) return;
    onActivate();
  };
  return (
    <div
      ref={ref}
      role={role}
      tabIndex={tabIndex}
      className={`ws-row ${className}`}
      data-activatable={splitActivate || undefined}
      data-density={density}
      data-done={done || undefined}
      data-derived={derived}
      style={{ '--ws-indent': `${rowIndentPx(indent)}px`, ...style } as CSSProperties}
      onKeyDown={keyDown}
      onClick={click}
      {...props}
    >
      {leading && <span className="ws-row-leading">{leading}</span>}
      {splitActivate ? (
        <button type="button" className="ws-row-body ws-row-main" onClick={onActivate}>
          <span className="ws-row-title">{title}</span>
          {meta && <span className="ws-row-meta">{meta}</span>}
        </button>
      ) : (
        <span className="ws-row-body">
          <span className="ws-row-title">{title}</span>
          {meta && <span className="ws-row-meta">{meta}</span>}
        </span>
      )}
      {trailing && <span className="ws-row-trailing">{trailing}</span>}
    </div>
  );
}

/**
 * One line above a list: the scope (or a breadcrumb trail), the filters, then
 * search and the view switch. On a narrow screen the filters scroll sideways
 * rather than wrapping the bar onto a second and third line.
 */
export function Toolbar({
  label,
  leading,
  filters,
  trailing,
  sticky = false,
  className = '',
}: {
  label: string;
  leading?: ReactNode;
  filters?: ReactNode;
  trailing?: ReactNode;
  sticky?: boolean;
  className?: string;
}) {
  return (
    <div role="group" aria-label={label} className={`ws-toolbar ${className}`} data-sticky={sticky || undefined}>
      {leading && <div className="ws-toolbar-leading">{leading}</div>}
      {filters && <div className="ws-toolbar-filters">{filters}</div>}
      {trailing && <div className="ws-toolbar-trailing">{trailing}</div>}
    </div>
  );
}

type RevealPhase = 'closed' | 'mounting' | 'opening' | 'open' | 'closing';

/** Past the longest reveal leg, in case `transitionend` never comes. */
const REVEAL_BUFFER_MS = 40;

/**
 * The lifecycle behind `.reveal` (index.css). Opening un-hides the body
 * collapsed, sets `data-open` a frame later, and marks it `data-settled` once
 * the rows land, so focus rings and shadows inside stop being clipped. Closing
 * drops both at once, makes the body inert, and hides it when the rows finish.
 * Spread `props` on the `.reveal` element, whose single child is the body.
 */
export function useReveal(open: boolean) {
  const ref = useRef<HTMLDivElement>(null);
  const [phase, setPhase] = useState<RevealPhase>(open ? 'open' : 'closed');
  useLayoutEffect(() => {
    setPhase((current) => {
      if (open) return current === 'closed' ? 'mounting' : current === 'closing' ? 'opening' : current;
      return current === 'closed' ? current : 'closing';
    });
  }, [open]);
  useEffect(() => {
    if (phase === 'mounting') {
      const frame = requestAnimationFrame(() => {
        // Style the collapsed frame first, or there is nothing to transition from.
        void ref.current?.offsetHeight;
        setPhase((current) => (current === 'mounting' ? 'opening' : current));
      });
      return () => cancelAnimationFrame(frame);
    }
    if (phase !== 'opening' && phase !== 'closing') return;
    const settled = phase === 'opening' ? 'open' : 'closed';
    const timer = window.setTimeout(
      () => setPhase((current) => (current === phase ? settled : current)),
      (phase === 'opening' ? duration[3] : duration[2]) * 1000 + REVEAL_BUFFER_MS,
    );
    return () => window.clearTimeout(timer);
  }, [phase]);
  const onTransitionEnd = (event: TransitionEvent<HTMLElement>) => {
    if (event.target !== event.currentTarget || event.propertyName !== 'grid-template-rows') return;
    setPhase((current) => (current === 'opening' ? 'open' : current === 'closing' ? 'closed' : current));
  };
  return {
    phase,
    /** Mid-flight, for a `data-animating` hook such as paint containment. */
    animating: phase === 'mounting' || phase === 'opening' || phase === 'closing',
    props: {
      ref,
      'data-open': phase === 'opening' || phase === 'open' ? '' : undefined,
      'data-settled': phase === 'open' ? '' : undefined,
      hidden: phase === 'closed',
      inert: phase === 'closing' || undefined,
      onTransitionEnd,
    },
  };
}

/** A `.reveal` with its single body wrapper; `onClosed` fires once it has fully folded away. */
export function Reveal({
  open,
  onClosed,
  className = '',
  children,
  ...props
}: { open: boolean; onClosed?: () => void } & Omit<HTMLAttributes<HTMLDivElement>, 'hidden'>) {
  const reveal = useReveal(open);
  const closed = reveal.phase === 'closed';
  const wasClosed = useRef(closed);
  useEffect(() => {
    if (closed && !wasClosed.current) onClosed?.();
    wasClosed.current = closed;
  }, [closed, onClosed]);
  return (
    <div {...props} {...reveal.props} className={`reveal ${className}`}>
      <div>{children}</div>
    </div>
  );
}

/**
 * A titled group: Backlog's lanes, the drawer's parts, Settings' groups. Its
 * count and action sit on the title's line; a collapsible one folds under its
 * title, which stays a heading for the page's outline.
 */
export function Section({
  title,
  count,
  badge,
  action,
  collapsible = false,
  open,
  defaultOpen = true,
  onOpenChange,
  level = 2,
  className = '',
  children,
}: {
  title: ReactNode;
  count?: number;
  badge?: ReactNode;
  action?: ReactNode;
  collapsible?: boolean;
  /** Controlled open state; leave out to let the section keep its own. */
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  level?: 2 | 3;
  className?: string;
  children: ReactNode;
}) {
  const id = useId();
  const [ownOpen, setOwnOpen] = useState(defaultOpen);
  const shown = !collapsible || (open ?? ownOpen);
  const reveal = useReveal(shown);
  const Heading = level === 2 ? 'h2' : 'h3';
  const toggle = () => {
    const next = !shown;
    if (open === undefined) setOwnOpen(next);
    onOpenChange?.(next);
  };
  const name = (
    <>
      <span className="ws-section-name">{title}</span>
      {count != null && <span className="ws-section-count numeral">{count}</span>}
      {badge}
    </>
  );
  return (
    <section
      className={`ws-section ${className}`}
      aria-labelledby={`${id}-title`}
      data-collapsible={collapsible || undefined}
      data-open={shown || undefined}
      data-animating={reveal.animating || undefined}
    >
      <div className="ws-section-head">
        <Heading id={`${id}-title`} className="ws-section-title">
          {collapsible ? (
            <button
              type="button"
              className="ws-section-toggle"
              aria-expanded={shown}
              aria-controls={`${id}-body`}
              onClick={toggle}
            >
              <Chevron open={shown} />
              {name}
            </button>
          ) : (
            name
          )}
        </Heading>
        {action && <div className="ws-section-action">{action}</div>}
      </div>
      <div id={`${id}-body`} className="ws-section-body reveal" {...reveal.props}>
        <div>{children}</div>
      </div>
    </section>
  );
}

/** The disclosure mark: points right when folded, down when open. */
export function Chevron({ open, className = '' }: { open: boolean; className?: string }) {
  return (
    <svg
      viewBox="0 0 16 16"
      aria-hidden
      className={`ws-chevron ${className}`}
      data-open={open || undefined}
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="m6 4 4 4-4 4" />
    </svg>
  );
}

export interface PopoverTriggerProps {
  ref: Ref<HTMLButtonElement>;
  'aria-expanded': boolean;
  'aria-controls': string;
  'aria-haspopup': 'dialog';
  onClick: () => void;
}

/**
 * Anchored disclosure dialog: opens from its trigger, closes on Escape or outside
 * pointerdown, and restores focus to its trigger when dismissed with Escape.
 */
export function Popover({
  label,
  trigger,
  open: controlledOpen,
  defaultOpen = false,
  onOpenChange,
  align = 'start',
  side = 'bottom',
  className = '',
  children,
}: {
  label: string;
  trigger: (props: PopoverTriggerProps) => ReactNode;
  open?: boolean;
  defaultOpen?: boolean;
  onOpenChange?: (open: boolean) => void;
  align?: 'start' | 'end';
  side?: 'bottom' | 'top';
  className?: string;
  children: ReactNode;
}) {
  const panelId = useId();
  const wrapRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const reduced = useReducedMotion();
  const [ownOpen, setOwnOpen] = useState(defaultOpen);
  const [shiftX, setShiftX] = useState(0);
  const open = controlledOpen ?? ownOpen;

  const setOpen = (next: boolean) => {
    if (controlledOpen === undefined) setOwnOpen(next);
    onOpenChange?.(next);
  };

  useLayoutEffect(() => {
    if (!open) {
      setShiftX(0);
      return;
    }
    const el = panelRef.current;
    if (!el || typeof window === 'undefined') return;
    const rect = el.getBoundingClientRect();
    if (!rect.width) return;
    const pad = 8;
    const maxRight = window.innerWidth - pad;
    let delta = 0;
    if (rect.right > maxRight) delta = maxRight - rect.right;
    if (rect.left + delta < pad) delta = pad - rect.left;
    setShiftX(Math.round(delta));
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if (event.key !== 'Escape') return;
      event.preventDefault();
      event.stopPropagation();
      if (controlledOpen === undefined) setOwnOpen(false);
      onOpenChange?.(false);
      triggerRef.current?.focus();
    };
    const onPointerDown = (event: PointerEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        if (controlledOpen === undefined) setOwnOpen(false);
        onOpenChange?.(false);
      }
    };
    document.addEventListener('keydown', onKeyDown);
    document.addEventListener('pointerdown', onPointerDown);
    return () => {
      document.removeEventListener('keydown', onKeyDown);
      document.removeEventListener('pointerdown', onPointerDown);
    };
  }, [open, controlledOpen, onOpenChange]);

  const origin = `${side === 'top' ? 'bottom' : 'top'} ${align === 'end' ? 'right' : 'left'}`;
  const enterY = side === 'top' ? 4 : -4;

  return (
    <div ref={wrapRef} className="ws-popover">
      {trigger({
        ref: triggerRef,
        'aria-expanded': open,
        'aria-controls': panelId,
        'aria-haspopup': 'dialog',
        onClick: () => setOpen(!open),
      })}
      <AnimatePresence>
        {open && (
          <m.div
            key="popover"
            ref={panelRef}
            id={panelId}
            role="dialog"
            aria-label={label}
            className={`ws-popover-panel ${className}`}
            data-align={align}
            data-side={side}
            // The edge clamp is its own `translate`, apart from the entrance's transform.
            style={{ transformOrigin: origin, translate: `${shiftX}px 0` }}
            initial={reduced ? { opacity: 0 } : { opacity: 0, y: enterY, scale: 0.96 }}
            animate={
              reduced
                ? { opacity: 1, transition: { duration: duration[1] } }
                : { opacity: 1, y: 0, scale: 1, transition: { duration: duration[1], ease: easing.enter } }
            }
            exit={
              reduced
                ? { opacity: 0, transition: { duration: duration[1] } }
                : {
                    opacity: 0,
                    y: enterY,
                    scale: 0.96,
                    transition: { duration: duration[1], ease: easing.exit },
                  }
            }
          >
            {children}
          </m.div>
        )}
      </AnimatePresence>
    </div>
  );
}

export interface SwatchOption<Id extends string> {
  id: Id;
  label?: ReactNode;
  ariaLabel?: string;
  blurb?: ReactNode;
  preview: ReactNode;
  badge?: ReactNode;
  itemClassName?: string;
  itemProps?: Record<string, unknown>;
}

/**
 * Shared single-choice grid for Looks, Palettes, Icon sets, Brand options, and Accents.
 * Reuses Radix ToggleGroup semantics while centralizing swatch states and touch targets.
 */
export function SwatchGrid<Id extends string>({
  label,
  options,
  value,
  onChange,
  variant = 'cards',
  className = '',
}: {
  label: string;
  options: readonly SwatchOption<Id>[];
  value: Id;
  onChange: (value: Id) => void;
  variant?: 'cards' | 'compact' | 'dots';
  className?: string;
}) {
  return (
    <ToggleGroupPrimitive.Root
      type="single"
      value={value}
      onValueChange={(next) => {
        if (next) onChange(next as Id);
      }}
      aria-label={label}
      data-variant={variant}
      className={`ws-swatch-grid ${className}`}
    >
      {options.map((option) => (
        <ToggleGroupPrimitive.Item
          key={option.id}
          value={option.id}
          aria-label={option.ariaLabel}
          className={`${variant === 'dots' ? 'ws-swatch-dot' : 'ws-swatch-option'} ${option.itemClassName ?? ''}`}
          {...(option.itemProps ?? {})}
        >
          {option.preview}
          {variant !== 'dots' && (option.label !== undefined || option.badge !== undefined) && (
            <span className="ws-swatch-name">
              {option.label}
              {option.badge}
            </span>
          )}
          {variant !== 'dots' && option.blurb !== undefined && (
            <span className="ws-swatch-blurb say">{option.blurb}</span>
          )}
        </ToggleGroupPrimitive.Item>
      ))}
    </ToggleGroupPrimitive.Root>
  );
}
