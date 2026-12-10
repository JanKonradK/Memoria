import { afterEach, vi } from 'vitest';
import { cleanup } from '@testing-library/react';

window.scrollTo = vi.fn();

if (!('ResizeObserver' in globalThis)) {
  globalThis.ResizeObserver = class {
    observe(): void {}
    unobserve(): void {}
    disconnect(): void {}
  } as unknown as typeof ResizeObserver;
}

if (!window.matchMedia) {
  window.matchMedia = ((query: string) => {
    const minWidth = /\(min-width:\s*(\d+)px\)/.exec(query);
    const maxWidth = /\(max-width:\s*(\d+)px\)/.exec(query);
    const matches = minWidth
      ? window.innerWidth >= Number(minWidth[1])
      : maxWidth
        ? window.innerWidth <= Number(maxWidth[1])
        : query.includes('prefers-reduced-motion: reduce');
    return {
      matches,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    };
  }) as unknown as typeof window.matchMedia;
}

afterEach(() => {
  cleanup();
  localStorage.clear();
  window.history.replaceState({}, '', '/');
});
