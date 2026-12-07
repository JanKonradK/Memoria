import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { PRESETS, serversFor } from '@memoria/shared';

/**
 * The Stage 3 performance gate: four tree games seeded, every place visited,
 * the Backlog tree kept virtualized, the Achievements preset accessible and
 * inside the viewport, and scrolling plus tab switches holding a median frame
 * under 50 ms. The median, not the worst frame, so a single GC pause or a cold
 * lazy chunk never flakes it; a real scrolling regression moves every frame.
 */

const GAMES = ['genshin', 'hsr', 'zzz', 'wuwa'] as const;
/** Mounted tree rows per virtualized TreeList and across all 4 games (~12 lane trees). */
const MAX_PER_TREE_ROWS = 45;
const MAX_MOUNTED_ROWS = 160;
const MAX_MEDIAN_FRAME_MS = 50;

async function seedFourGames(page: Page) {
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
  const entries = GAMES.map((key) => {
    const preset = PRESETS.find((item) => item.key === key)!;
    const server = serversFor(key)[0];
    return { preset, pick: server ? { server: server.id, tz: server.tz } : { tz: preset.tz } };
  });
  await page.evaluate(async (list) => {
    const { useApp, flushPersist } = await import(/* @vite-ignore */ '/src/store.ts');
    for (const { preset, pick } of list) useApp.getState().addGameFromPreset(preset, pick);
    await flushPersist();
  }, entries);
  await page.reload();
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
}

async function seriousAxe(page: Page) {
  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze();
  return violations
    .filter((issue) => issue.impact === 'serious' || issue.impact === 'critical')
    .map((issue) => `${issue.id}: ${issue.nodes.map((node) => node.target.join(' ')).join(', ')}`);
}

const fitsViewport = (page: Page) => page.evaluate(() => document.documentElement.scrollWidth <= innerWidth);

/** Starts recording requestAnimationFrame deltas; `stopFrames` returns them. */
async function startFrames(page: Page) {
  await page.evaluate(() => {
    const frames: number[] = [];
    let last = performance.now();
    let running = true;
    const tick = (now: number) => {
      frames.push(now - last);
      last = now;
      if (running) requestAnimationFrame(tick);
    };
    requestAnimationFrame((now) => {
      last = now;
      requestAnimationFrame(tick);
    });
    Object.assign(window, {
      __memoriaFrames: frames,
      __memoriaStopFrames: () => {
        running = false;
      },
    });
  });
}

async function stopFrames(page: Page): Promise<number[]> {
  return page.evaluate(() => {
    const win = window as unknown as { __memoriaFrames: number[]; __memoriaStopFrames: () => void };
    win.__memoriaStopFrames();
    return win.__memoriaFrames.slice();
  });
}

const median = (values: readonly number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return sorted.length % 2 ? sorted[mid]! : (sorted[mid - 1]! + sorted[mid]!) / 2;
};

/** One rendered frame, so each scroll step paints before the next. */
const nextFrame = (page: Page) =>
  page.evaluate(() => new Promise<void>((resolve) => requestAnimationFrame(() => resolve())));

test('four tree games: virtualized Backlog, accessible Achievements, and a median frame under 50 ms', async ({
  page,
}, info) => {
  test.skip(!['desktop', 'android-s23'].includes(info.project.name), 'The gate runs on desktop and the S23 phone');
  test.setTimeout(90_000);
  await seedFourGames(page);
  const nav = page.getByRole('navigation', { name: 'Primary' });
  const place = (name: string) => nav.getByRole('button', { name, exact: true });

  // Every place opens with four games tracked.
  await place('Today').click();
  await place('Backlog').click();
  await expect(page.getByRole('heading', { level: 1, name: 'Backlog' })).toBeVisible();
  await place('Calendar').click();
  await place('Settings').click();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await place('Backlog').click();
  await expect(page.getByRole('heading', { level: 1, name: 'Backlog' })).toBeVisible();

  // Unfold the first few folded branches so the tree is far longer than a screen.
  const items = page.locator('[role="treeitem"]');
  const trees = page.locator('[role="tree"]');
  await expect(items.first()).toBeVisible();
  for (let step = 0; step < 12; step++) {
    const folded = page.locator('[role="treeitem"][aria-expanded="false"] .ws-tree-twisty').first();
    if ((await folded.count()) === 0) break;
    await folded.click();
  }
  const checkMountedCaps = async () => {
    expect(await items.count()).toBeLessThanOrEqual(MAX_MOUNTED_ROWS);
    const perTree = await trees.evaluateAll((list) =>
      list.map((tree) => tree.querySelectorAll('[role="treeitem"]').length),
    );
    for (const count of perTree) expect(count).toBeLessThanOrEqual(MAX_PER_TREE_ROWS);
  };
  await checkMountedCaps();

  // Scroll through the tree top to bottom and back, then switch Backlog views, recording frames.
  const views = page.getByRole('radiogroup', { name: 'Backlog view' });
  const phone = (page.viewportSize()?.width ?? 1280) <= 767;
  await startFrames(page);
  if (phone) {
    // Phones use page-scroll windowing (no nested 480px tree scroller): scroll the window and confirm real row recycling.
    const beforeRefs = await items.evaluateAll((list) => list.map((el) => el.getAttribute('data-ref')));
    for (let step = 0; step < 24; step++) {
      await page.evaluate(() => window.scrollBy(0, window.innerHeight * 0.6));
      await nextFrame(page);
    }
    const scrolledY = await page.evaluate(() => window.scrollY);
    expect(scrolledY).toBeGreaterThan(400);
    await checkMountedCaps();
    const afterRefs = await items.evaluateAll((list) => list.map((el) => el.getAttribute('data-ref')));
    expect(afterRefs).not.toEqual(beforeRefs);
    for (let step = 0; step < 24; step++) {
      await page.evaluate(() => window.scrollBy(0, -window.innerHeight * 0.6));
      await nextFrame(page);
    }
  } else {
    for (let index = 0; index < (await trees.count()); index++) {
      const tree = trees.nth(index);
      for (let step = 0; step < 20; step++) {
        await tree.evaluate((element) => element.scrollBy(0, element.clientHeight / 2));
        await nextFrame(page);
      }
      await checkMountedCaps();
      for (let step = 0; step < 20; step++) {
        await tree.evaluate((element) => element.scrollBy(0, -element.clientHeight / 2));
        await nextFrame(page);
      }
    }
  }
  for (const view of ['Ending soon', 'By deadline', 'Tree'] as const) {
    const radio = views.getByRole('radio', { name: view, exact: true });
    if ((await radio.count()) === 0) continue;
    await radio.click();
    await nextFrame(page);
  }
  const frames = await stopFrames(page);
  expect(frames.length).toBeGreaterThan(10);
  const frameMedian = median(frames);
  info.annotations.push({ type: 'median frame', description: `${frameMedian.toFixed(1)} ms over ${frames.length}` });
  expect(frameMedian).toBeLessThanOrEqual(MAX_MEDIAN_FRAME_MS);

  // The Achievements preset: all four catalogs load, categories listed, accessible and inside the viewport.
  await views.getByRole('radio', { name: 'Achievements', exact: true }).click();
  await expect(page.getByText('Loading achievements…')).toHaveCount(0, { timeout: 15_000 });
  await expect(page.getByRole('meter', { name: / achievements$/ })).toHaveCount(GAMES.length);
  const categories = page.locator('.ws-section-toggle');
  expect(await categories.count()).toBeGreaterThan(GAMES.length);
  await categories.first().click();
  await expect(page.locator('[data-ach]').first()).toBeVisible();
  expect(await fitsViewport(page)).toBe(true);
  expect(await seriousAxe(page)).toEqual([]);
  await page.screenshot({ path: info.outputPath('perf-gate-achievements.png') });
});
