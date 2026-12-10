import * as DropdownMenuPrimitive from '@radix-ui/react-dropdown-menu';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import type { ChecklistItem, Game } from '@memoria/shared';
import { useUI } from '../../ui-store';
import { useMediaQuery } from '../../hooks';
import { titleStyle, useTitleFont } from '../../fonts';
import { gameInk, gameTitleInk } from '../../game-color';
import { useGround } from '../../theme';
import { localResetLabel } from '../../util';
import { gameServerLabel } from '../../server-choice';
import { useCatchUpUnread } from '../../catch-up-status';
import { openGame } from '../../workspace-navigation';
import { useConnectors } from '../../connectors-state';
import { GameLogo } from '../GameLogo';
import { AttentionIndicator } from '../AttentionIndicator';
import { Pill, ProgressBar } from '../primitives';
import { Btn, ServerChip, Tooltip } from '../ui';

const MENU_ITEM =
  'flex min-h-11 cursor-pointer items-center rounded-ui-sm px-3 text-body text-fg-soft outline-none transition-colors data-[highlighted]:bg-fill-2 data-[highlighted]:text-fg fine:min-h-9';
const HEADER_BTN = 'inline-flex shrink-0 items-center gap-2';

function HeaderIcon({
  children,
  strokeWidth,
  className = '',
}: {
  children: ReactNode;
  strokeWidth?: string;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 20 20"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth}
      className={`icon h-4 w-4${className ? ` ${className}` : ''}`}
      aria-hidden
    >
      {children}
    </svg>
  );
}

/** Reads a linked game's live numbers through HoYoLAB or SKPORT. */
function LiveRefreshButton({ game }: { game: Game }) {
  const provider = useConnectors((store) =>
    store.status?.hoyolab.gameLinks[game.id] ? 'hoyolab' : store.status?.skport?.gameLinks[game.id] ? 'skport' : null,
  );
  const busy = useConnectors((store) => Boolean(store.busy[`refresh:${game.id}`]));
  const backoffUntil = useConnectors((store) => store.status?.hoyolab.backoffUntilMs);
  const [clock, setClock] = useState(() => Date.now());
  useEffect(() => {
    if (backoffUntil == null) return;
    const timer = window.setTimeout(() => setClock(Date.now()), Math.max(0, backoffUntil - Date.now()) + 50);
    return () => window.clearTimeout(timer);
  }, [backoffUntil]);
  const waiting = provider === 'hoyolab' && backoffUntil != null && backoffUntil > clock;
  const [failure, setFailure] = useState('');

  if (!provider || game.paused) return null;
  const name = provider === 'skport' ? 'SKPORT' : 'HoYoLAB';
  const refresh = () => {
    setFailure('');
    void import('../../connectors')
      .then(({ refreshHoyolab, refreshSkport }) =>
        provider === 'skport' ? refreshSkport(game.id) : refreshHoyolab(game.id),
      )
      .catch(() => undefined)
      .then((applied) => {
        if (applied === undefined) setFailure(useConnectors.getState().notice?.text ?? `${name} could not be read.`);
      });
  };

  return (
    <Tooltip content={failure || (waiting ? `${name} asked Memoria to wait` : `Read live numbers from ${name}`)}>
      <Btn
        type="button"
        className={`relative ${HEADER_BTN}`}
        aria-label={`Refresh live numbers for ${game.name}`}
        aria-busy={busy || undefined}
        disabled={busy || waiting}
        onClick={refresh}
      >
        <HeaderIcon strokeWidth="1.7" className={busy ? 'motion-safe:animate-spin' : ''}>
          <path d="M15.5 8a6 6 0 0 0-10.6-2.3M4.5 12a6 6 0 0 0 10.6 2.3" strokeLinecap="round" />
          <path d="M4.6 3v3h3M15.4 17v-3h-3" strokeLinecap="round" strokeLinejoin="round" />
        </HeaderIcon>
        {failure && <span aria-hidden className="catch-up-dot" />}
        <span role="status" className="sr-only">
          {failure}
        </span>
      </Btn>
    </Tooltip>
  );
}

/** Drags a region of the screen to read in, in the Windows app. */
function SnipReadingButton({ game }: { game: Game }) {
  const busy = useConnectors((store) => Boolean(store.busy.capture));
  if (game.paused || !window.memoriaDesktop?.connectors?.screenshot?.capture) return null;
  return (
    <Tooltip content="Snip screenshot reading (Shift+S)">
      <Btn
        type="button"
        className={HEADER_BTN}
        aria-label="Snip screenshot reading"
        aria-keyshortcuts="Shift+S"
        aria-busy={busy || undefined}
        disabled={busy}
        onClick={() =>
          void import('../../connectors').then(
            ({ captureScreenshot }) => captureScreenshot('snip'),
            () => undefined,
          )
        }
      >
        <HeaderIcon strokeWidth="1.7">
          <path
            d="M3 7V4.5A1.5 1.5 0 0 1 4.5 3H7M13 3h2.5A1.5 1.5 0 0 1 17 4.5V7M17 13v2.5a1.5 1.5 0 0 1-1.5 1.5H13M7 17H4.5A1.5 1.5 0 0 1 3 15.5V13"
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          <path d="M7.5 10h5M10 7.5v5" strokeLinecap="round" />
        </HeaderIcon>
      </Btn>
    </Tooltip>
  );
}

/** Opens the game's News tab, where it catches up; a dot marks unread versions. */
function CatchUpButton({ game }: { game: Game }) {
  const { total, unread } = useCatchUpUnread(game);
  const setGameTab = useUI((s) => s.setGameTab);
  if (total === 0) return null;
  return (
    <Tooltip
      content={unread > 0 ? `${unread} new ${unread === 1 ? 'version' : 'versions'} to catch up on` : 'Catch up'}
    >
      <Btn
        type="button"
        className={`relative ${HEADER_BTN}`}
        aria-label={`Catch up on ${game.name}${unread > 0 ? `, ${unread} new` : ''}`}
        onClick={() => {
          setGameTab('news');
          openGame(game.id);
        }}
      >
        <HeaderIcon>
          <path d="M3 5.5h14v9H3zM7.5 17.5h5M8.5 7.8v4.4L12.3 10z" strokeLinecap="round" strokeLinejoin="round" />
        </HeaderIcon>
        {unread > 0 && <span aria-hidden className="catch-up-dot" />}
      </Btn>
    </Tooltip>
  );
}

export function GameControlsHeader({
  game,
  dailies,
  now,
  localTz,
  onEdit,
  onBack,
  urgent,
  layout = 'card',
  managingEvents,
  onToggleEvents,
  eventsPanelId,
  actions,
  actionsEnd,
}: {
  game: Game;
  dailies: ChecklistItem[];
  now: number;
  localTz: string;
  onEdit: () => void;
  onBack?: () => void;
  urgent: boolean;
  layout?: 'card' | 'focus';
  managingEvents: boolean;
  onToggleEvents: () => void;
  eventsPanelId: string;
  /** The game's own actions, before Edit. */
  actions?: ReactNode;
  /** Joins the end of the actions, after the game's own. */
  actionsEnd?: ReactNode;
}) {
  const focusEvents = useRef(false);
  const ground = useGround();
  useTitleFont(game.titleFont);
  const wide = useMediaQuery('(min-width: 900px)');
  const fullLogo = Boolean(onBack) && wide;
  const completed = dailies.filter((daily) => daily.done).length;
  const accountLabel = game.accountLabel?.trim();
  const resetLabel = localResetLabel(game, localTz, now);
  const regionLabel = gameServerLabel(game, now);

  function toggleEvents() {
    focusEvents.current = !managingEvents;
    onToggleEvents();
  }

  return (
    <div className="game-card-heading relative z-10 flex items-center gap-3">
      {onBack && (
        <Tooltip content="Back to Today (Alt+Left)">
          <button
            type="button"
            data-workspace-back
            onClick={onBack}
            aria-label="Back to Today"
            aria-keyshortcuts="Alt+ArrowLeft"
            className="workspace-back shell-control shrink-0"
          >
            <svg viewBox="0 0 20 20" className="icon h-5 w-5" fill="none" stroke="currentColor" aria-hidden>
              <path d="m11 4-6 6 6 6M5 10h11" strokeLinecap="round" strokeLinejoin="round" />
            </svg>
          </button>
        </Tooltip>
      )}
      {layout === 'focus' && <GameLogo game={game} size={fullLogo ? 136 : 72} />}
      <div
        className={`game-card-title relative min-w-0 flex-1 py-0.5 text-left ${layout === 'focus' ? '' : 'focus-ring-group -ml-1 cursor-pointer rounded-ui-md px-1 transition hover:bg-fill-2'}`}
      >
        <div className="game-card-title-row flex min-w-0 items-center gap-2">
          <h2
            className={`min-w-0 ${layout === 'focus' ? 'text-title min-[1600px]:text-heading' : 'truncate text-heading'} text-fg`}
            style={{ ...titleStyle(game.titleFont), color: `var(--game-ink, ${gameTitleInk(game, ground, 4.5)})` }}
          >
            {game.name}
            {layout !== 'focus' && (
              <button
                type="button"
                onClick={onEdit}
                aria-label={`Edit ${game.name}${accountLabel ? `, ${accountLabel}` : ''}`}
                className="after:absolute after:inset-0 after:rounded-ui-md after:content-['']"
              />
            )}
          </h2>
          {!game.paused && dailies.length > 0 && (
            <ProgressBar
              variant="ring"
              size={layout === 'focus' ? 40 : 32}
              stroke={3}
              value={completed / dailies.length}
              color={gameInk(game, ground)}
              className="game-daily-ring shrink-0"
              aria-label={`${completed} of ${dailies.length} dailies done`}
              role="img"
            >
              {completed}/{dailies.length}
            </ProgressBar>
          )}
          {accountLabel && layout !== 'focus' && (
            <>
              <span aria-hidden className="h-3 w-px shrink-0 bg-line-edge" />
              <span className="min-w-0 max-w-[40%] shrink-0 truncate text-body font-semibold text-fg-soft">
                {accountLabel}
              </span>
            </>
          )}
          {game.paused && (
            <Pill variant="paused" size="md">
              paused
            </Pill>
          )}
        </div>
        <div className="game-card-status mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-label text-muted">
          <ServerChip label={regionLabel} className="max-w-20 truncate" />
          {layout === 'focus' && accountLabel && <span className="[overflow-wrap:anywhere]">{accountLabel}</span>}
          <span>reset {resetLabel}</span>
          {urgent && <AttentionIndicator />}
        </div>
      </div>
      <div className="game-card-actions flex shrink-0 items-center gap-2" aria-label={`${game.name} tracking controls`}>
        {actions}
        <CatchUpButton game={game} />
        <span className="game-card-sources" role="group" aria-label={`Read ${game.name} numbers`}>
          <LiveRefreshButton game={game} />
          <SnipReadingButton game={game} />
        </span>
        <DropdownMenuPrimitive.Root>
          <Tooltip content={`Edit ${game.name} settings or events`}>
            <DropdownMenuPrimitive.Trigger asChild>
              <Btn type="button" className={HEADER_BTN} aria-label={`Edit ${game.name}`}>
                <HeaderIcon>
                  <path
                    d="M13.3 3.7a1.7 1.7 0 0 1 2.4 2.4L7.4 14.4 4 15l.6-3.4z"
                    strokeLinecap="round"
                    strokeLinejoin="round"
                  />
                </HeaderIcon>
              </Btn>
            </DropdownMenuPrimitive.Trigger>
          </Tooltip>
          <DropdownMenuPrimitive.Portal>
            <DropdownMenuPrimitive.Content
              align="end"
              sideOffset={6}
              className="popover-motion z-50 min-w-44 rounded-ui-lg bg-popover p-1 shadow-float ring-1 ring-line-strong"
              onCloseAutoFocus={(event) => {
                if (!focusEvents.current) return;
                focusEvents.current = false;
                event.preventDefault();
                document.getElementById(eventsPanelId)?.querySelector<HTMLElement>('h2')?.focus();
              }}
            >
              <DropdownMenuPrimitive.Item onSelect={onEdit} className={MENU_ITEM}>
                Game settings
              </DropdownMenuPrimitive.Item>
              <DropdownMenuPrimitive.Item onSelect={toggleEvents} aria-controls={eventsPanelId} className={MENU_ITEM}>
                {managingEvents ? 'Close events' : 'Manage events'}
              </DropdownMenuPrimitive.Item>
            </DropdownMenuPrimitive.Content>
          </DropdownMenuPrimitive.Portal>
        </DropdownMenuPrimitive.Root>
        {actionsEnd}
      </div>
    </div>
  );
}
