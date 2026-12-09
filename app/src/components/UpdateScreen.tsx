import { useEffect, useRef } from 'react';
import * as DialogPrimitive from '@radix-ui/react-dialog';
import {
  APP_VERSION,
  displayVersion,
  dismissUpdateNotice,
  downloadUpdate,
  installUpdate,
  releaseChanges,
  updateTarget,
  useAppUpdate,
} from '../app-update';
import { useReducedMotion } from '../hooks';
import { duration } from '../motion';
import { keepOpenForWindowChrome, useDialogsSuspended } from './ConfirmDialog';
import { Btn } from './ui';

/** Release notes are short Markdown. Show headings, bullets and link text, nothing more. */
export function ReleaseNotes({ text }: { text: string }) {
  const inline = (line: string) => line.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/[*_`]/g, '');
  // The version heading is already shown above the notes.
  const lines = text
    .split(/\r?\n/)
    .filter((line) => line.trim() && !line.trim().startsWith('|') && !/^#\s+Memoria\b/i.test(line));
  if (lines.length === 0) return null;
  // Each heading starts a group of its own; lines before the first one are a group with no heading.
  const groups: { heading: string | null; items: { text: string; bullet: boolean }[] }[] = [];
  for (const line of lines) {
    const heading = /^#+\s+(.*)$/.exec(line);
    if (heading) {
      groups.push({ heading: inline(heading[1] ?? ''), items: [] });
      continue;
    }
    if (!groups.length) groups.push({ heading: null, items: [] });
    const bullet = /^\s*[-*]\s+(.*)$/.exec(line);
    groups.at(-1)!.items.push({ text: inline(bullet ? (bullet[1] ?? '') : line), bullet: Boolean(bullet) });
  }
  return (
    <div className="space-y-4 text-body text-fg-soft">
      {groups.map((group, index) => (
        <div key={index} className="space-y-2">
          {group.heading && <h3 className="font-semibold text-fg">{group.heading}</h3>}
          {group.items.length > 0 && (
            <ul className="space-y-2">
              {group.items.map((item, at) => (
                <li key={at} className={item.bullet ? 'relative pl-5' : ''}>
                  {item.bullet && (
                    <span aria-hidden className="absolute left-0 text-accent-fg">
                      •
                    </span>
                  )}
                  {item.text}
                </li>
              ))}
            </ul>
          )}
        </div>
      ))}
    </div>
  );
}

/** One pass of the sliver across the track while the size of the download is unknown. */
const INDETERMINATE_MS = duration[4] * 4 * 1000;

/**
 * How far the download has come, as a thin pill above the buttons. With no
 * size to measure against, a short sliver travels the track (and holds still
 * under reduced motion); once ready, it is full.
 */
function DownloadProgress({ progress, ready }: { progress: number | null; ready: boolean }) {
  const reduced = useReducedMotion();
  const fill = useRef<HTMLSpanElement>(null);
  const known = ready ? 1 : progress;
  const indeterminate = known === null;
  useEffect(() => {
    const node = fill.current;
    if (!indeterminate || reduced || !node || typeof node.animate !== 'function') return;
    const sweep = node.animate([{ transform: 'translateX(-100%)' }, { transform: 'translateX(334%)' }], {
      duration: INDETERMINATE_MS,
      easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
      iterations: Infinity,
    });
    return () => sweep.cancel();
  }, [indeterminate, reduced]);
  const value = known === null ? null : Math.round(Math.min(1, Math.max(0, known)) * 100);
  return (
    <div
      role="progressbar"
      aria-label="Download"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={value ?? undefined}
      className="isolate h-1 w-full overflow-hidden rounded-ui-full bg-(--progress-track)"
    >
      <span
        ref={fill}
        className={`block h-full rounded-ui-full bg-(--color-accent) ${
          indeterminate ? 'w-[30%]' : 'w-full transition-transform duration-(--dur-4) ease-(--ease-move)'
        }`}
        style={indeterminate ? undefined : { transform: `translateX(calc(-100% + ${value! / 100} * 100%))` }}
      />
    </div>
  );
}

const BIG_BUTTON = '!min-h-12 !px-6 !text-body';

/** A newer version takes the whole screen: every change since this copy, then Update or Later. */
export function UpdateScreen() {
  const { open, status, release, progress, error } = useAppUpdate();
  const suspended = useDialogsSuspended();
  const target = updateTarget();
  if (!release || target === 'none') return null;
  const changes = releaseChanges(release);
  const downloading = status === 'downloading';
  const date = (value: string | null) =>
    value ? new Date(value).toLocaleDateString(undefined, { dateStyle: 'medium' }) : '';

  const primary =
    status === 'ready' ? (
      <Btn kind="primary" className={BIG_BUTTON} onClick={() => void installUpdate()}>
        <span key="ready" className="fade-in">
          Restart and update
        </span>
      </Btn>
    ) : (
      <Btn kind="primary" className={BIG_BUTTON} disabled={downloading} onClick={() => void downloadUpdate()}>
        {downloading
          ? `Downloading${progress === null ? '…' : ` ${Math.round(progress * 100)}%`}`
          : target === 'download'
            ? 'Download'
            : 'Update'}
      </Btn>
    );

  return (
    <DialogPrimitive.Root
      open={open && !suspended}
      onOpenChange={(next) => !next && !downloading && dismissUpdateNotice()}
    >
      <DialogPrimitive.Portal>
        <DialogPrimitive.Content
          aria-describedby={undefined}
          onInteractOutside={keepOpenForWindowChrome}
          className="fixed inset-0 z-[75] flex flex-col bg-surface-0 outline-none data-[state=closed]:animate-[fadeOut_var(--dur-1)_var(--ease-exit)] data-[state=open]:animate-[fadeIn_var(--dur-2)_var(--ease-enter)]"
          style={{
            paddingTop: 'max(env(safe-area-inset-top), var(--desktop-chrome-h))',
            paddingBottom: 'env(safe-area-inset-bottom)',
          }}
        >
          <header className="mx-auto w-full max-w-2xl px-6 pt-10 pb-6">
            <p className="text-meta text-muted">
              {displayVersion(APP_VERSION)} → {displayVersion(release.version)}
            </p>
            <DialogPrimitive.Title className="mt-1 text-hero font-semibold tracking-tight text-fg">
              Update available
            </DialogPrimitive.Title>
          </header>

          <div className="min-h-0 flex-1 overflow-y-auto">
            <div className="mx-auto w-full max-w-2xl space-y-8 px-6 pb-8">
              {changes.map((change) => (
                <section key={change.version} aria-label={displayVersion(change.version)}>
                  <h2 className="flex items-baseline gap-3 border-b border-line pb-2 text-title font-semibold text-fg">
                    {displayVersion(change.version)}
                    <span className="text-meta font-normal text-muted">{date(change.publishedAt)}</span>
                  </h2>
                  <div className="pt-3">
                    <ReleaseNotes text={change.notes} />
                  </div>
                </section>
              ))}
            </div>
          </div>

          <footer className="border-t border-line">
            <div className="mx-auto flex w-full max-w-2xl flex-wrap items-center gap-3 px-6 py-4">
              {(downloading || status === 'ready') && (
                <DownloadProgress progress={progress} ready={status === 'ready'} />
              )}
              {error && (
                <p role="alert" className="w-full text-body text-danger-fg">
                  {error}
                </p>
              )}
              {primary}
              <Btn className={BIG_BUTTON} disabled={downloading} onClick={dismissUpdateNotice}>
                Later
              </Btn>
            </div>
          </footer>
        </DialogPrimitive.Content>
      </DialogPrimitive.Portal>
    </DialogPrimitive.Root>
  );
}
