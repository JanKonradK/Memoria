import { useId, useMemo, useState, type CSSProperties, type ReactNode } from 'react';
import {
  actBy,
  activePassiveBonuses,
  nextQuietWindow,
  quietWindowAt,
  type GameEvent,
  type Settings,
  type TodayMark,
  type TodayPlan,
} from '@memoria/shared';
import type { Derived } from '../../selectors';
import { useApp } from '../../store';
import { useUI, type TodayWidgetId } from '../../ui-store';
import { useMediaQuery } from '../../hooks';
import { SEED_EVENTS, SEED_RENAMED } from '../../data/seed-feed';
import { useCopyCode, useLiveCodes } from '../../codes';
import { fmtDur, moveItem } from '../../util';
import { openGame } from '../../workspace-navigation';
import { CodeClaim, markCodeRedeemed } from '../CodeClaim';
import { GameLogo } from '../GameLogo';
import { Pill, ProgressBar, Tick } from '../primitives';
import { Sheet } from '../Sheet';
import { Btn, Tooltip } from '../ui';
import { bonusModifier } from './ActiveNow';
import type { StoryRow } from './NextInStory';
import { gameWithAccount, type StepGame } from './StepRow';
import { WIDGET_CATALOG } from './WidgetPicker';
import { countdown, hhmm, listNames } from './step-format';

const HOUR = 3_600_000;
const KIND_WORD = { cap: 'caps', reset: 'resets', event: 'events end' } as const;
const CLUSTER_MS = 10 * 60_000;
const FEED = { events: SEED_EVENTS, renamed: SEED_RENAMED };
const CODE_LINK_CLASS =
  'min-h-8 shrink-0 content-center px-1 text-label font-semibold text-accent-fg underline underline-offset-4';

function clusterMarks(marks: TodayMark[]): TodayMark[] {
  const out: TodayMark[] = [];
  for (const mark of marks) {
    const last = out.at(-1);
    if (last && mark.at - last.at <= CLUSTER_MS) {
      out[out.length - 1] = {
        at: last.at,
        gameIds: [...new Set([...last.gameIds, ...mark.gameIds])],
        kinds: [...new Set([...last.kinds, ...mark.kinds])],
      };
    } else {
      out.push(mark);
    }
  }
  return out;
}

function UnpinBtn({ id }: { id: TodayWidgetId }) {
  const toggle = useUI((ui) => ui.toggleTodayWidget);
  const title = WIDGET_CATALOG[id].title;
  return (
    <button
      type="button"
      className="pin-unpin"
      aria-label={`Hide ${title} widget`}
      title={`Hide ${title}`}
      onClick={(event) => {
        event.stopPropagation();
        toggle(id);
      }}
    >
      ×
    </button>
  );
}

/**
 * Today Widget Pinboard: user-selectable, drag-rearrangeable Apple widgets
 * giving live daily pulse, energy radar across every game, full-icon next
 * checkpoints (no +1 hiding), active 2x drops & banners, live redeem codes,
 * and quick-tick story queue.
 */
export function DayStrip({
  derived,
  plan,
  now,
  settings,
  games,
  events = [],
  story = [],
}: {
  derived?: Derived;
  plan: TodayPlan;
  now: number;
  settings: Settings;
  games: Map<string, StepGame>;
  events?: readonly GameEvent[];
  story?: readonly StoryRow[];
}) {
  const zone = settings.localTz;
  const pinnedAll = useUI((ui) => ui.todayWidgets);
  const setWidgets = useUI((ui) => ui.setTodayWidgets);
  const openSheet = useUI((ui) => ui.openSheet);
  const phone = useMediaQuery('(max-width: 767px)');
  const stripHeadingId = useId();
  const sheetHeadingId = useId();
  const [expandedId, setExpandedId] = useState<Exclude<TodayWidgetId, 'upcoming'> | null>(null);
  const [dragging, setDragging] = useState<TodayWidgetId | null>(null);
  const [over, setOver] = useState<TodayWidgetId | null>(null);
  const [codeNote, setCodeNote] = useState('');
  const { copied, message, copy } = useCopyCode();

  const boardIds = pinnedAll.filter((id): id is Exclude<TodayWidgetId, 'upcoming'> => id !== 'upcoming');
  const marks = clusterMarks(plan.marks);
  const doneCount = Math.max(0, plan.total - plan.open);
  const ratio = plan.total > 0 ? doneCount / plan.total : 1;
  const allDone = plan.total > 0 && plan.open === 0;
  const firstMark = marks[0];
  const quiet = quietWindowAt(settings, now) ?? nextQuietWindow(settings, now);
  const showQuiet = Boolean(quiet && quiet.start < plan.until);
  const roster = useMemo(() => [...games.values()], [games]);
  const activeGames = useMemo(() => roster.map((entry) => entry.game), [roster]);
  const liveCodes = useLiveCodes(activeGames, now);

  // Per-game daily checklist progress for the Daily Pulse widget.
  const dailyBreakdown = useMemo(() => {
    if (!derived) return [];
    const rows: Array<{ entry: StepGame; done: number; total: number }> = [];
    for (const entry of roster) {
      const dailies = (derived.checklistByGame.get(entry.game.id) ?? []).filter((item) => item.cadence === 'daily');
      if (dailies.length === 0) continue;
      rows.push({ entry, done: dailies.filter((item) => item.done).length, total: dailies.length });
    }
    return rows.sort((a, b) => a.done / a.total - b.done / b.total || b.total - a.total);
  }, [derived, roster]);

  // Live energy status across all active games for the Energy Radar widget.
  const energyRadar = useMemo(() => {
    if (!derived) return [];
    const items = roster
      .map((entry) => {
        const { resource, projection } = derived.primaryEnergy(entry.game.id);
        if (!resource) return null;
        const known = Boolean(projection?.hasSnapshot);
        const value = known ? projection!.value : null;
        const level = known && resource.cap > 0 ? Math.min(1, projection!.precise / resource.cap) : 0;
        const full = Boolean(known && projection!.isFull);
        const msLeft = known && !full && projection!.fullAt != null ? Math.max(0, projection!.fullAt - now) : null;
        return { entry, resource, known, value, level, full, msLeft };
      })
      .filter((x): x is NonNullable<typeof x> => Boolean(x));
    return items.sort((a, b) => {
      if (a.full !== b.full) return a.full ? -1 : 1;
      if (a.msLeft != null && b.msLeft != null) return a.msLeft - b.msLeft;
      if (a.known !== b.known) return a.known ? -1 : 1;
      return a.entry.game.sort - b.entry.game.sort;
    });
  }, [derived, roster, now]);

  // Live 2x drops + active limited banners for the Drops & Banners widget.
  const activeFeed = useMemo(() => {
    const bonuses = activePassiveBonuses(events, FEED, now)
      .filter((item) => games.has(item.gameId))
      .map((item) => ({
        key: `bonus:${item.eventId}`,
        eventId: item.eventId,
        gameId: item.gameId,
        badge: bonusModifier(item.title),
        kind: 'bonus' as const,
        title: item.title,
        left: item.end - now,
      }));
    const bonusIds = new Set(bonuses.map((b) => b.eventId));
    const banners = events
      .filter(
        (ev) =>
          !ev.deleted &&
          !bonusIds.has(ev.id) &&
          ev.type === 'banner' &&
          games.has(ev.gameId) &&
          ev.start <= now &&
          ev.end > now,
      )
      .sort((a, b) => a.end - b.end)
      .slice(0, 6)
      .map((ev) => ({
        key: `banner:${ev.id}`,
        eventId: ev.id,
        gameId: ev.gameId,
        badge: 'Banner',
        kind: 'banner' as const,
        title: ev.name,
        left: ev.end - now,
      }));
    return [...bonuses, ...banners];
  }, [events, games, now]);

  const jumpToCheckpoint = (mark: TodayMark) => {
    const clock = hhmm(mark.at, zone);
    const headings = [...document.querySelectorAll<HTMLElement>('.today-steps-group h2')];
    const target =
      headings.find((el) => el.textContent?.includes(clock)) ??
      (mark.at - now <= HOUR ? headings.find((el) => el.textContent?.includes('Within the hour')) : undefined);
    if (target) {
      target.closest('.today-steps-group')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
      return;
    }
    if (mark.gameIds[0]) openGame(mark.gameIds[0]);
  };

  const dragProps = (id: TodayWidgetId) => ({
    draggable: true,
    'data-widget': id,
    'data-dragging': dragging === id ? '' : undefined,
    'data-drag-over': over === id && dragging !== id ? '' : undefined,
    onDragStart: (event: React.DragEvent<HTMLElement>) => {
      setDragging(id);
      event.dataTransfer.effectAllowed = 'move';
      event.dataTransfer.setData('text/plain', id);
    },
    onDragOver: (event: React.DragEvent<HTMLElement>) => {
      if (!dragging || dragging === id) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = 'move';
      setOver(id);
    },
    onDragLeave: () => {
      if (over === id) setOver(null);
    },
    onDrop: (event: React.DragEvent<HTMLElement>) => {
      event.preventDefault();
      const source = (dragging ?? event.dataTransfer.getData('text/plain')) as TodayWidgetId;
      const next = moveItem(pinnedAll, source, id);
      if (next) setWidgets(next);
      setDragging(null);
      setOver(null);
    },
    onDragEnd: () => {
      setDragging(null);
      setOver(null);
    },
  });

  if (boardIds.length === 0) return null;

  const renderTitle = (id: Exclude<TodayWidgetId, 'upcoming'>, label: string, inSheet: boolean) =>
    phone && !inSheet ? (
      <button type="button" className="pin-title pin-title-btn" onClick={() => setExpandedId(id)}>
        <span>{label}</span>
        <span className="pin-title-expand" aria-hidden>
          ↗
        </span>
      </button>
    ) : (
      <span className="pin-title">{label}</span>
    );

  const renderWidget = (id: Exclude<TodayWidgetId, 'upcoming'>, inSheet = false): ReactNode => {
    const drag = phone || inSheet ? {} : dragProps(id);
    const headingId = inSheet ? sheetHeadingId : stripHeadingId;
    switch (id) {
      case 'pulse':
        return (
          <article
            key={id}
            className="pin-widget pin-pulse"
            data-complete={allDone || undefined}
            data-in-sheet={inSheet || undefined}
            {...drag}
          >
            <div className="pin-head">
              {renderTitle('pulse', 'Daily Pulse', inSheet)}
              {!inSheet && (
                <div className="pin-head-end">
                  <UnpinBtn id="pulse" />
                </div>
              )}
            </div>
            <div className="pin-pulse-top">
              <ProgressBar
                variant="ring"
                size={phone && !inSheet ? 32 : 54}
                stroke={phone && !inSheet ? 3.5 : 5}
                value={ratio}
                color={allDone ? 'var(--color-ok)' : 'var(--color-accent)'}
              >
                {allDone ? (
                  <svg viewBox="0 0 20 20" aria-hidden className="icon h-5 w-5" fill="none" stroke="currentColor">
                    <path d="m5 10.5 3.5 3.5L15 7" strokeLinecap="round" strokeLinejoin="round" />
                  </svg>
                ) : (
                  <span className="today-deck-pct numeral">{Math.round(ratio * 100)}%</span>
                )}
              </ProgressBar>
              <div className="today-deck-pulse-copy">
                {(!phone || inSheet) && (
                  <div className="today-deck-stat numeral">
                    {plan.total === 0 ? 'All clear' : allDone ? 'All done' : `${plan.open} steps left`}
                  </div>
                )}
                <div className="today-deck-meta numeral">
                  {firstMark
                    ? phone && !inSheet
                      ? `Next ${hhmm(firstMark.at, zone)} · ${countdown(firstMark.at - now)}`
                      : `Next deadline ${hhmm(firstMark.at, zone)} · ${countdown(firstMark.at - now)}`
                    : showQuiet && quiet
                      ? `Quiet ${hhmm(quiet.start, zone)}–${hhmm(quiet.end, zone)}`
                      : 'No deadlines in 24h'}
                </div>
              </div>
            </div>
            {dailyBreakdown.length > 0 && (
              <div className="pin-pulse-games">
                {dailyBreakdown.slice(0, inSheet ? dailyBreakdown.length : 4).map(({ entry, done, total }) => (
                  <button
                    key={entry.game.id}
                    type="button"
                    className="pin-pulse-row"
                    onClick={() => openGame(entry.game.id)}
                  >
                    <GameLogo game={entry.logo} size={22} pulse={false} />
                    <span className="pin-pulse-name">{entry.game.short}</span>
                    <span className="pin-bar" aria-hidden>
                      <i style={{ transform: `scaleX(${done / total})`, background: entry.ink }} />
                    </span>
                    <span className="pin-pulse-frac numeral">
                      {done}/{total}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </article>
        );
      case 'energy':
        return (
          <article key={id} className="pin-widget pin-energy" data-in-sheet={inSheet || undefined} {...drag}>
            <div className="pin-head">
              {renderTitle('energy', 'Energy Radar', inSheet)}
              <div className="pin-head-end">
                <span className="pin-badge numeral">{energyRadar.length} bars</span>
                {!inSheet && <UnpinBtn id="energy" />}
              </div>
            </div>
            {energyRadar.length === 0 ? (
              <p className="today-deck-empty">Add a game with regenerating energy to track caps here.</p>
            ) : (
              <div className="pin-energy-grid">
                {energyRadar.map(({ entry, resource, known, value, level, full, msLeft }) => (
                  <button
                    key={entry.game.id}
                    type="button"
                    className="pin-energy-cell"
                    data-full={full || undefined}
                    onClick={() => openGame(entry.game.id)}
                  >
                    <GameLogo game={entry.logo} size={30} pulse={false} />
                    <span className="pin-energy-info">
                      <span className="pin-energy-top">
                        <span className="pin-energy-name">{entry.game.short}</span>
                        <span
                          className="pin-energy-when numeral"
                          data-tone={full ? 'danger' : msLeft != null && msLeft < 2 * HOUR ? 'warn' : undefined}
                        >
                          {full ? 'FULL' : msLeft != null ? fmtDur(msLeft) : 'Read'}
                        </span>
                      </span>
                      <span className="pin-energy-bottom">
                        <span className="pin-bar" aria-hidden>
                          <i style={{ transform: `scaleX(${level})`, background: entry.ink }} />
                        </span>
                        <span className="pin-energy-val numeral">
                          {known ? value : '—'}/{resource.cap}
                        </span>
                      </span>
                    </span>
                  </button>
                ))}
              </div>
            )}
          </article>
        );
      case 'checkpoints':
        return (
          <section
            key={id}
            className="pin-widget pin-checkpoints"
            aria-labelledby={headingId}
            data-in-sheet={inSheet || undefined}
            {...drag}
          >
            <h2 id={headingId} className="sr-only">
              The next 24 hours
            </h2>
            <div className="pin-head">
              {renderTitle('checkpoints', 'Next Checkpoints', inSheet)}
              <div className="pin-head-end">
                {showQuiet && quiet && (
                  <span className="pin-badge numeral">
                    Quiet {hhmm(quiet.start, zone)}–{hhmm(quiet.end, zone)}
                  </span>
                )}
                {!inSheet && <UnpinBtn id="checkpoints" />}
              </div>
            </div>
            {marks.length === 0 ? (
              <p className="today-deck-empty">No caps, resets, or event deadlines in the next 24h.</p>
            ) : (
              <ol className="today-deck-marks">
                {marks.map((mark) => {
                  const due = actBy(settings, mark.at, now) - now;
                  const onlyResets = mark.kinds.every((kind) => kind === 'reset');
                  const tone =
                    due <= HOUR
                      ? 'rose'
                      : !onlyResets && (due < 8 * HOUR || (plan.quiet && mark.at <= plan.quiet.end))
                        ? 'warn'
                        : 'calm';
                  const names = mark.gameIds.map((gid) => {
                    const game = games.get(gid);
                    return game ? gameWithAccount(game, true) : '';
                  });
                  const clock = hhmm(mark.at, zone);
                  const leftLabel = countdown(mark.at - now);
                  return (
                    <li key={`${mark.at}:${mark.gameIds.join()}`} className="today-deck-mark" data-tone={tone}>
                      <Tooltip content={`${clock} · ${listNames(names)}`}>
                        <button
                          type="button"
                          className="today-deck-pill"
                          onClick={() => {
                            if (inSheet) setExpandedId(null);
                            jumpToCheckpoint(mark);
                          }}
                        >
                          <span className="today-deck-pill-top">
                            <span className="today-deck-dot" aria-hidden />
                            <span className="today-deck-clock numeral">{clock}</span>
                            <span className="today-deck-in numeral">{leftLabel}</span>
                          </span>
                          <span className="today-deck-pill-bottom">
                            <span className="today-strip-faces" aria-hidden>
                              {mark.gameIds.map((gid) => {
                                const game = games.get(gid);
                                return game ? <GameLogo key={gid} game={game.logo} size={24} pulse={false} /> : null;
                              })}
                            </span>
                            <span className="today-deck-pill-who">{names.filter(Boolean).join(', ')}</span>
                          </span>
                          <span className="sr-only">
                            {clock}: {listNames(names)}, {mark.kinds.map((kind) => KIND_WORD[kind]).join(' and ')}
                          </span>
                        </button>
                      </Tooltip>
                    </li>
                  );
                })}
              </ol>
            )}
          </section>
        );
      case 'active':
        return (
          <article
            key={id}
            className="pin-widget pin-active"
            data-active-now
            data-in-sheet={inSheet || undefined}
            {...drag}
          >
            <div className="pin-head">
              {renderTitle('active', 'Drops & Banners', inSheet)}
              <div className="pin-head-end">
                <span className="pin-badge numeral">{activeFeed.length} live</span>
                {!inSheet && <UnpinBtn id="active" />}
              </div>
            </div>
            {activeFeed.length === 0 ? (
              <p className="today-deck-empty">No 2× drop events or limited banners active right now.</p>
            ) : (
              <ul className="pin-list">
                {activeFeed.slice(0, inSheet ? activeFeed.length : 5).map((item) => {
                  const entry = games.get(item.gameId);
                  if (!entry) return null;
                  return (
                    <li key={item.key}>
                      <button
                        type="button"
                        className="pin-list-row"
                        onClick={() => openSheet({ kind: 'eventPeek', eventId: item.eventId })}
                      >
                        <GameLogo game={entry.logo} size={28} pulse={false} />
                        <span className="pin-list-copy">
                          <span className="pin-list-title">{item.title}</span>
                          <span className="pin-list-sub">
                            <span className="pin-tag" data-kind={item.kind}>
                              {item.badge}
                            </span>
                            <span>{entry.game.short}</span>
                          </span>
                        </span>
                        <span className="pin-list-right numeral">{fmtDur(item.left)}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </article>
        );
      case 'codes':
        return (
          <article key={id} className="pin-widget pin-codes" data-in-sheet={inSheet || undefined} {...drag}>
            <div className="pin-head">
              {renderTitle('codes', 'Redeem Codes', inSheet)}
              <div className="pin-head-end">
                <span className="pin-badge numeral">{liveCodes.length} active</span>
                {!inSheet && <UnpinBtn id="codes" />}
              </div>
            </div>
            {liveCodes.length === 0 ? (
              <p className="today-deck-empty">All live gift codes claimed across your games.</p>
            ) : (
              <>
                <ul className="pin-codes-list">
                  {liveCodes
                    .slice(0, inSheet ? liveCodes.length : 4)
                    .map(({ game, key, code, rewards, expiresAt, redeemUrl, customId }) => {
                      const entry = games.get(game.id);
                      return (
                        <li key={`${game.id}:${code}`} className="pin-code-row">
                          {entry && <GameLogo game={entry.logo} size={26} pulse={false} />}
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center gap-1.5">
                              <code className="numeral select-all text-meta font-bold text-fg">{code}</code>
                              {expiresAt && (
                                <span className="numeral text-label text-muted">{fmtDur(expiresAt - now)}</span>
                              )}
                            </div>
                            <Tooltip content={rewards}>
                              <div className="truncate text-label text-muted">
                                {game.short} · {rewards}
                              </div>
                            </Tooltip>
                          </div>
                          <span className="pin-code-actions">
                            <Btn className="shrink-0" onClick={() => void copy(code)} aria-label={`Copy ${code}`}>
                              {copied === code ? 'Copied' : 'Copy'}
                            </Btn>
                            <CodeClaim
                              game={game}
                              item={{ code, key, customId, redeemUrl }}
                              linkClassName={CODE_LINK_CLASS}
                              onDone={setCodeNote}
                            />
                            <Btn
                              className="shrink-0"
                              onClick={() =>
                                markCodeRedeemed(game.id, { code, key, customId }, `Marked ${code} redeemed`)
                              }
                              aria-label={`Mark ${code} redeemed`}
                            >
                              ✓
                            </Btn>
                          </span>
                        </li>
                      );
                    })}
                </ul>
                {(codeNote || message) && (
                  <p role="status" className="mt-1 text-label text-muted">
                    {codeNote || message}
                  </p>
                )}
              </>
            )}
          </article>
        );
      case 'story':
        return (
          <article key={id} className="pin-widget pin-story" data-in-sheet={inSheet || undefined} {...drag}>
            <div className="pin-head">
              {renderTitle('story', 'Story Queue', inSheet)}
              <div className="pin-head-end">
                <span className="pin-badge numeral">{story.length}</span>
                {!inSheet && <UnpinBtn id="story" />}
              </div>
            </div>
            {story.length === 0 ? (
              <p className="today-deck-empty">All unlocked main story quests complete.</p>
            ) : (
              <ul className="pin-list">
                {story.slice(0, inSheet ? story.length : 5).map((row) => {
                  const entry = games.get(row.game.id);
                  const left = row.leaf.deadline != null ? row.leaf.deadline - now : null;
                  return (
                    <li key={`${row.game.id}:${row.leaf.ref}`} className="pin-story-item">
                      <button
                        type="button"
                        className="today-story-tick"
                        aria-label={`Mark ${row.leaf.title} done`}
                        onClick={() => {
                          const undo = useApp.getState().dispatchAction({
                            kind: 'track.mark',
                            gameId: row.game.id,
                            ref: row.leaf.ref,
                            state: 'done',
                          });
                          if (undo) {
                            useUI
                              .getState()
                              .showUndo(`${row.leaf.title} done`, () => useApp.getState().dispatchAction(undo));
                          }
                        }}
                      >
                        <Tick color={row.game.color} checked={false} checkEnter="auto" />
                      </button>
                      <button
                        type="button"
                        className="pin-list-row pin-story-open"
                        onClick={() =>
                          useUI.getState().openBacklog({ gameId: row.game.id, preset: 'all', focusRef: row.leaf.ref })
                        }
                      >
                        {entry && <GameLogo game={entry.logo} size={24} pulse={false} />}
                        <span className="pin-list-copy">
                          <span className="pin-list-title">{row.leaf.title}</span>
                          <span className="pin-list-sub">
                            <span>{row.game.short}</span>
                            {row.leaf.questTitle !== row.leaf.title && <span>· {row.leaf.questTitle}</span>}
                          </span>
                        </span>
                        {left != null && left > 0 && (
                          <Pill variant={left < 86_400_000 ? 'danger' : 'warn'}>{fmtDur(left)}</Pill>
                        )}
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}
          </article>
        );
    }
  };

  return (
    <>
      <div className="today-pinboard" style={{ '--pin-count': boardIds.length } as CSSProperties}>
        {boardIds.map((id) => renderWidget(id, false))}
      </div>
      {phone && (
        <Sheet
          open={expandedId != null}
          onClose={() => setExpandedId(null)}
          title={expandedId ? WIDGET_CATALOG[expandedId].title : ''}
        >
          {expandedId && renderWidget(expandedId, true)}
        </Sheet>
      )}
    </>
  );
}
