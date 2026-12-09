import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { expect, it, vi } from 'vitest';
import { ConfirmHost, confirmDialog } from '../src/components/ConfirmDialog';
import { WindowChrome } from '../src/components/WindowChrome';
import {
  initDesktopHost,
  type DesktopHost,
  type DesktopSurfaceChange,
  type DesktopWindow,
  type DesktopWindowState,
} from '../src/desktop-host';

function fakeHost() {
  let emit: (state: DesktopWindowState) => void = () => undefined;
  let maximized = false;
  const state = () => ({ maximized, focused: true, zoom: 1 });
  const host: DesktopWindow = {
    minimize: vi.fn(async () => undefined),
    toggleMaximize: vi.fn(async () => {
      maximized = !maximized;
      return state();
    }),
    close: vi.fn(async () => undefined),
    getState: vi.fn(async () => state()),
    onStateChanged: (listener) => {
      emit = listener;
      return () => (emit = () => undefined);
    },
  };
  return { host, emit: (next: DesktopWindowState) => emit(next) };
}

it('marks the page while it is shown and drives the window from its buttons', async () => {
  const { host, emit } = fakeHost();
  const { unmount } = render(<WindowChrome host={host} />);
  expect(document.documentElement).toHaveAttribute('data-desktop-chrome');
  const bar = document.querySelector('[data-window-chrome]')!;
  await waitFor(() => expect(bar).toHaveAttribute('data-active'));

  fireEvent.click(screen.getByRole('button', { name: 'Maximize' }));
  expect(await screen.findByRole('button', { name: 'Restore' })).toBeInTheDocument();
  // A change made through Windows (a double-click, Snap) arrives as an event.
  act(() => emit({ maximized: false, focused: false, zoom: 1.25 }));
  expect(screen.getByRole('button', { name: 'Maximize' })).toBeInTheDocument();
  expect(bar).not.toHaveAttribute('data-active');

  // Pressing a caption button never moves focus off what was being typed into.
  const close = screen.getByRole('button', { name: 'Close' });
  expect(fireEvent.mouseDown(close)).toBe(false);
  fireEvent.click(close);
  fireEvent.click(screen.getByRole('button', { name: 'Minimize' }));
  expect(host.close).toHaveBeenCalledOnce();
  expect(host.minimize).toHaveBeenCalledOnce();

  unmount();
  expect(document.documentElement).not.toHaveAttribute('data-desktop-chrome');
});

it('keeps a dialog open when its title bar is pressed, but not when the page is', async () => {
  render(
    <>
      <div data-window-chrome="">
        <button type="button">Minimize</button>
      </div>
      <p>Page</p>
      <ConfirmHost />
    </>,
  );
  const settled = vi.fn();
  void confirmDialog({ title: 'Discard your unsaved changes?' }).then(settled);
  const dialog = await screen.findByRole('alertdialog');
  // Radix starts listening for outside presses a moment after opening.
  await new Promise((done) => setTimeout(done, 10));

  // A press outside a dialog dismisses it on the click that ends it.
  const press = (target: HTMLElement) => {
    fireEvent.pointerDown(target);
    fireEvent.mouseDown(target);
    fireEvent.pointerUp(target);
    fireEvent.mouseUp(target);
    fireEvent.click(target);
  };
  press(screen.getByText('Minimize', { selector: 'button' }));
  await new Promise((done) => setTimeout(done, 10));
  expect(dialog).toBeInTheDocument();
  expect(settled).not.toHaveBeenCalled();

  press(screen.getByText('Page'));
  await waitFor(() => expect(settled).toHaveBeenCalledWith(false));
});

it('draws a clean frameless bar: no title text, thin-stroke glyphs, not the Segoe caption font', async () => {
  const { host } = fakeHost();
  render(<WindowChrome host={host} />);
  const bar = document.querySelector<HTMLElement>('[data-window-chrome]')!;
  await waitFor(() => expect(bar).toHaveAttribute('data-active'));
  // The rail already carries the brand; the bar names nothing.
  expect(bar).not.toHaveTextContent(/\S/);
  expect(bar.textContent).not.toMatch(/[]/);
  for (const name of ['Minimize', 'Maximize', 'Close']) {
    const button = screen.getByRole('button', { name });
    expect(button).toHaveAttribute('tabindex', '-1');
    const glyph = button.querySelector('svg')!;
    expect(glyph).toHaveAttribute('aria-hidden', 'true');
    expect(glyph).toHaveAttribute('stroke-width', '1.4');
    expect(glyph).toHaveAttribute('stroke-linecap', 'round');
  }
  expect(screen.getByRole('button', { name: 'Close' })).toHaveAttribute('data-close', '');

  // Maximized, the middle glyph turns into two layered squares.
  const single = screen.getByRole('button', { name: 'Maximize' }).querySelector('svg')!.innerHTML;
  fireEvent.click(screen.getByRole('button', { name: 'Maximize' }));
  const restore = await screen.findByRole('button', { name: 'Restore' });
  expect(restore.querySelector('svg')!.innerHTML).not.toBe(single);
  expect(restore.querySelectorAll('svg > *').length).toBe(2);
});

it('maximizes on a double-click of the bar, but not of its buttons', async () => {
  const { host } = fakeHost();
  render(<WindowChrome host={host} />);
  const bar = document.querySelector<HTMLElement>('[data-window-chrome]')!;
  fireEvent.doubleClick(screen.getByRole('button', { name: 'Minimize' }));
  expect(host.toggleMaximize).not.toHaveBeenCalled();
  fireEvent.doubleClick(bar);
  expect(host.toggleMaximize).toHaveBeenCalledOnce();
  expect(await screen.findByRole('button', { name: 'Restore' })).toBeInTheDocument();
});

it('runs the caption buttons to the window edges, painting the pill inside', () => {
  const css = readFileSync(join(import.meta.dirname, '..', 'src', 'window-chrome.css'), 'utf8');
  /** The body of the top-level rule written exactly as `selector {`. */
  const rule = (selector: string) => {
    const start = css.indexOf(`
${selector} {`);
    return start < 0 ? undefined : css.slice(start, css.indexOf('}', start));
  };
  // A flick into the top-right corner lands on Close: no gap or padding at the edges.
  expect(rule('.window-chrome-buttons')).toMatch(/align-self: stretch;[\s\S]*gap: 0;[\s\S]*padding-right: 0;/);
  expect(rule('.window-chrome-buttons button')).toMatch(
    /height: 100%;[\s\S]*border-radius: 0;[\s\S]*background: none;/,
  );
  expect(rule('.window-chrome-buttons button[data-close]')).toContain('width: 48px;');
  // The rounded pill is the ::before; only its fill animates, never its inset.
  const pill = rule('.window-chrome-buttons button::before');
  expect(pill).toMatch(/inset: 4px 3px;[\s\S]*border-radius: var\(--radius-ui-md\);/);
  expect(pill).toMatch(/transition: background-color /);
  expect(pill).not.toMatch(/transition:[^;]*inset/);
  expect(rule('.window-chrome-buttons button:hover::before')).toContain('var(--color-fill-2)');
  expect(rule('.window-chrome-buttons button[data-close]:hover::before')).toContain('var(--color-danger) 20%');
});

it('tells the host when a new surface has been drawn, two frames after it arrives', async () => {
  let emit: (next: DesktopSurfaceChange) => void = () => undefined;
  const surfacePainted = vi.fn(async () => undefined);
  const { host: base } = fakeHost();
  const desktop = {
    version: 1,
    window: {
      ...base,
      onSurfaceChanged: (listener: (next: DesktopSurfaceChange) => void) => {
        emit = listener;
        return () => (emit = () => undefined);
      },
      surfacePainted,
    },
    onCloseRequested: () => () => undefined,
    completeClose: vi.fn(),
  } as unknown as DesktopHost;
  const frames: FrameRequestCallback[] = [];
  const raf = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => frames.push(callback));
  Object.defineProperty(window, 'memoriaDesktop', { value: desktop, configurable: true });
  const stop = initDesktopHost()!;
  try {
    emit({ mode: 'compact', gameId: null, pinned: false, autoOpened: false, generation: 7 });
    expect(surfacePainted).not.toHaveBeenCalled();
    frames.shift()!(0);
    expect(surfacePainted).not.toHaveBeenCalled();
    frames.shift()!(16);
    expect(surfacePainted).toHaveBeenCalledWith(7);
    // A change without a number (an older host) asks nothing.
    emit({ mode: 'full', gameId: null, pinned: false, autoOpened: false });
    expect(frames).toHaveLength(0);
  } finally {
    stop();
    raf.mockRestore();
    Reflect.deleteProperty(window, 'memoriaDesktop');
  }
});
