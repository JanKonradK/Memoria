import { act, render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import { emptyState } from '@memoria/shared';

// The live pages keep their own minute clock, as the real ones do; the shell has none.
const views = vi.hoisted(() => ({
  today: vi.fn(() => <div>Today time: {useNow(60_000)}</div>),
  timeline: vi.fn(() => <div>Timeline time: {useNow(60_000)}</div>),
  settings: vi.fn(() => <div>Settings</div>),
  shell: vi.fn(() => <nav>Rail</nav>),
  editor: vi.fn(() => <div>Game editor</div>),
}));

vi.mock('../src/components/Today', () => ({ TodayRoute: views.today }));
vi.mock('../src/components/Timeline', () => ({ TimelinePage: views.timeline }));
vi.mock('../src/components/Settings', () => ({ SettingsPage: views.settings }));
vi.mock('../src/components/shell/AppRail', () => ({ AppRail: views.shell }));
vi.mock('../src/components/GameDetail', () => ({ GameDetailSheet: views.editor }));
vi.mock('../src/cloud-sync', () => ({ initCloudSync: vi.fn() }));
vi.mock('../src/data/remote-feed', () => ({ initRemoteFeed: vi.fn() }));
vi.mock('../src/sync', () => ({ initSync: vi.fn() }));
vi.mock('../src/pwa', () => ({ applyPwaUpdate: vi.fn() }));

import App from '../src/App';
import { useNow } from '../src/hooks';
import { useApp } from '../src/store';
import { useUI } from '../src/ui-store';

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

it('keeps countdown ticks and sheet navigation out of unrelated views', async () => {
  vi.useFakeTimers();
  vi.spyOn(useApp.getState(), 'load').mockResolvedValue();
  useApp.setState({ state: emptyState(), loaded: true, loadError: '' });
  useUI.setState({ tab: 'today', sheet: null });
  // Past first-run setup, which would otherwise take the whole screen.
  localStorage.setItem('memoria-onboarding', 'complete');
  const { unmount } = render(<App />);
  await act(() => vi.dynamicImportSettled());
  vi.clearAllMocks();

  await act(async () => {
    vi.advanceTimersByTime(60_000);
  });
  // The clock ticks on the minute itself, the latest one passed.
  expect(screen.getByText(`Today time: ${Date.now() - (Date.now() % 60_000)}`)).toBeInTheDocument();
  expect(views.shell).not.toHaveBeenCalled();
  vi.clearAllMocks();

  await act(async () => {
    useUI.getState().openSheet({ kind: 'game', gameId: 'test-game' });
    await vi.dynamicImportSettled();
  });
  expect(screen.getByText('Game editor')).toBeInTheDocument();
  expect(views.today).not.toHaveBeenCalled();
  expect(views.shell).not.toHaveBeenCalled();
  vi.clearAllMocks();

  await act(async () => {
    vi.advanceTimersByTime(60_000);
  });
  expect(views.today).toHaveBeenCalled();
  expect(views.editor).not.toHaveBeenCalled();

  await act(async () => {
    useUI.getState().setTab('settings');
    await vi.dynamicImportSettled();
  });
  expect(screen.getByText('Settings')).toBeInTheDocument();
  vi.clearAllMocks();
  await act(async () => {
    vi.advanceTimersByTime(60_000);
  });
  expect(views.settings).not.toHaveBeenCalled();
  expect(views.shell).not.toHaveBeenCalled();
  unmount();
});
