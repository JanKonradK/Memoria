import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { LazyMotion, MotionConfig } from 'motion/react';
import App from './App';
import { ErrorBoundary } from './components/ErrorBoundary';
import { TooltipProvider } from './components/ui';
import { initPwa } from './pwa';
import { initNative, isNativeApp } from './native';
import { accentFor, applyTheme, useUI } from './ui-store';
import { isDesktopApp } from './desktop-host';
import { applyLook } from './looks';
import { applyBrand, pickBrand } from './brand';
import { holdThemeColor, initSplash } from './splash';
import { initScreenScale } from './screen-scale';
import './index.css';
import './looks/looks.css';
// These aggregate axis files are the ONLY @fontsource entry points that carry
// `unicode-range` per subset — the per-subset files declare identical
// @font-face descriptors with no range, so importing both makes latin-ext win
// for every character and basic ASCII silently falls back to the system font.
// DM Sans carries every word and number: one variable upright and one variable
// italic cover every weight, so no oblique or bold is ever synthesized.
import '@fontsource-variable/dm-sans/wght.css';
import '@fontsource-variable/dm-sans/wght-italic.css';
// Per-game title faces load on demand (fonts.ts).

/** Loaded after first paint — see motion-features.ts. */
const loadMotionFeatures = () => import('./motion-features').then((module) => module.default);

// Before first paint: a theme applied inside React would flash the dark ground
// on a light-theme load, and that flash is the whole reason this runs here.
{
  const ui = useUI.getState();
  const { theme, palette, accents, look, detail } = ui;
  applyTheme(theme, palette, accentFor(accents, palette));
  applyLook(look, detail);
  // The backdrop and the intro's mark colour; the pre-paint script restored both already.
  applyBrand(pickBrand(ui));
}
// The intro in index.html is already playing; this arranges its exit.
// A touch screen draws at its own scale before anything lays out.
initScreenScale();
// Lets CSS drop what the Android WebView renders slowly (a live blur), whatever the pointer.
if (isNativeApp) document.documentElement.dataset.native = 'android';
holdThemeColor();
initSplash();
// Following the device: a change of its light or dark setting applies at once.
window.matchMedia?.('(prefers-color-scheme: light)').addEventListener?.('change', () => {
  const { themePreference, setThemePreference } = useUI.getState();
  if (themePreference === 'system') setThemePreference('system');
});
if (isDesktopApp()) {
  // The installed app carries its own assets. A service worker from an older
  // build must not keep serving stale code after the PC package is updated.
  void navigator.serviceWorker?.getRegistrations().then((registrations) => {
    return Promise.all(registrations.map((registration) => registration.unregister()));
  });
} else if (!isNativeApp) initPwa();
void initNative();
window.addEventListener('unhandledrejection', (event) => {
  console.error('Memoria unhandled rejection', event.reason);
});

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <LazyMotion features={loadMotionFeatures} strict>
      <MotionConfig reducedMotion="user">
        <ErrorBoundary>
          <TooltipProvider delayDuration={350} skipDelayDuration={150}>
            <App />
          </TooltipProvider>
        </ErrorBoundary>
      </MotionConfig>
    </LazyMotion>
  </StrictMode>,
);
