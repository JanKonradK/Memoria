/**
 * The intro in index.html, and its exit.
 *
 * The page paints the splash before any script and starts it once its still
 * first frame is on screen. The app loads and renders underneath; the moment it
 * has drawn (splashDone) the splash fades away. Nothing waits on the intro,
 * fonts or a look: they finish under a live page. The splash runs only on
 * opacity and transform, so the compositor keeps it smooth however busy the
 * page is underneath.
 */

/** The exit's own length, and a little past it in case animationend never comes. */
const LEAVE_FALLBACK_MS = 1000;
/** If the app never says it has drawn (a crash before first render), give the page back anyway. */
const LONGEST_MS = 9000;
/** The theme-color the splash shows in the phone's status bar. */
const GROUND = '#0c0d0f';

declare global {
  interface Window {
    /** performance.now() when index.html started the intro. */
    __memoriaSplashAt?: number;
  }
}

let done = false;
let leaving = false;
let heldThemeColor: string | null = null;

const splash = () => (typeof document === 'undefined' ? null : document.getElementById('splash'));
const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

function themeColor() {
  return document.querySelector('meta[name="theme-color"]');
}

/**
 * While the splash is up, the status bar and browser chrome are its ground, not
 * the theme's. Called once the theme has set the colour it should return to.
 */
export function holdThemeColor(): void {
  const meta = themeColor();
  if (!splash() || !meta) return;
  heldThemeColor = meta.getAttribute('content');
  meta.setAttribute('content', GROUND);
}

function remove(node: HTMLElement) {
  node.remove();
  if (heldThemeColor) themeColor()?.setAttribute('content', heldThemeColor);
  heldThemeColor = null;
}

async function leave(node: HTMLElement) {
  if (leaving) return;
  leaving = true;
  // The page underneath gets painted during the intro, not in the fade's first frame.
  node.classList.add('warm');
  // The window is hidden (the PC app shows it only once the page has loaded),
  // so nobody is watching: give the page back as it is.
  if (document.visibilityState === 'hidden') return remove(node);
  // Two frames: the app's first paint under the splash is done, so the fade
  // uncovers a finished page, not one still laying out.
  await nextFrame();
  await nextFrame();
  node.classList.add('leave');
  const fallback = setTimeout(() => remove(node), LEAVE_FALLBACK_MS);
  node.addEventListener('animationend', (event) => {
    if (event.target !== node) return;
    clearTimeout(fallback);
    remove(node);
  });
}

/**
 * The app has drawn its first real screen. Safe to call more than once and
 * from anywhere; the splash leaves straight away.
 */
export function splashDone(): void {
  if (done) return;
  done = true;
  const node = splash();
  if (node) void leave(node);
}

/** Before anything renders: a stuck start still ends. */
export function initSplash(): void {
  if (!splash()) return;
  setTimeout(splashDone, LONGEST_MS);
}
