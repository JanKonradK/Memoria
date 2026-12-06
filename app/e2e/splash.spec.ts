import { expect, test } from '@playwright/test';

// Every other spec runs without the intro: index.html skips it for automated
// browsers. Here the browser passes for a person's.
// The suite runs with reduced motion; the intro is the thing under test here.
test.use({ reducedMotion: 'no-preference' });

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(Navigator.prototype, 'webdriver', { get: () => false }));
});

test('the intro covers the loading app, then hands it over at once', async ({ page }) => {
  await page.goto('/');
  const splash = page.locator('#splash');
  await expect(splash).toHaveClass(/\bgo\b/);
  // Composited properties only: anything else would stall while the app parses.
  const animated = await page.evaluate(() =>
    document
      .getAnimations()
      .filter((animation) => (animation.effect as KeyframeEffect).target?.closest('#splash'))
      .flatMap((animation) => (animation.effect as KeyframeEffect).getKeyframes())
      .flatMap((frame) => Object.keys(frame))
      .filter((key) => !['offset', 'computedOffset', 'easing', 'composite'].includes(key)),
  );
  expect(animated.length).toBeGreaterThan(0);
  expect(new Set(animated)).toEqual(new Set(['opacity', 'transform']));
  // Nothing holds it: it leaves as soon as the app has drawn.
  await expect(splash).not.toBeAttached({ timeout: 2000 });
  await expect(page.locator('#root > *').first()).toBeVisible();
});
