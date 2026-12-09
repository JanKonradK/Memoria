import { useEffect, useLayoutEffect, useState } from 'react';
import { keepFocus, type DesktopWindow, type DesktopWindowState } from '../desktop-host';
import '../window-chrome.css';
import { CaptionGlyph } from './CaptionGlyph';

/**
 * The Windows app's frameless top edge. No title strip: the page's own ground
 * runs to the window's edge and this band, the same colour as the shell, is
 * where the window is dragged (Windows handles the drag, double-click and the
 * system menu through `app-region`). Three quiet caption buttons float in its
 * right corner. Loaded only in the Windows app.
 */
export function WindowChrome({ host }: { host: DesktopWindow }) {
  const [state, setState] = useState<DesktopWindowState>({ maximized: false, focused: true, zoom: 1 });

  // The rail, page bars and full-screen layers clear --desktop-chrome-h (index.css).
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.desktopChrome = '';
    return () => {
      delete root.dataset.desktopChrome;
    };
  }, []);

  useEffect(() => {
    let active = true;
    const stop = host.onStateChanged(setState);
    void host.getState().then(
      (next) => active && setState(next),
      () => undefined,
    );
    return () => {
      active = false;
      stop();
    };
  }, [host]);

  const toggleMaximize = () =>
    void host.toggleMaximize().then(
      (next) => setState(next),
      () => undefined,
    );

  return (
    <div
      data-window-chrome=""
      data-active={state.focused || undefined}
      className="window-chrome"
      // Reached only where Windows did not take the double-click itself.
      onDoubleClick={(event) => !(event.target as Element).closest('button') && toggleMaximize()}
    >
      <div className="window-chrome-buttons">
        <button
          type="button"
          tabIndex={-1}
          aria-label="Minimize"
          onMouseDown={keepFocus}
          onClick={() => void host.minimize().catch(() => undefined)}
        >
          <CaptionGlyph kind="minimize" />
        </button>
        <button
          type="button"
          tabIndex={-1}
          aria-label={state.maximized ? 'Restore' : 'Maximize'}
          onMouseDown={keepFocus}
          onClick={toggleMaximize}
        >
          <CaptionGlyph kind={state.maximized ? 'restore' : 'maximize'} />
        </button>
        <button
          type="button"
          tabIndex={-1}
          aria-label="Close"
          data-close=""
          onMouseDown={keepFocus}
          onClick={() => void host.close().catch(() => undefined)}
        >
          <CaptionGlyph kind="close" />
        </button>
      </div>
    </div>
  );
}
