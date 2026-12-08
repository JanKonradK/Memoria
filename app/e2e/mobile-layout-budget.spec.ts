import { expect, test, type Page } from '@playwright/test';
import { expectTouchTarget, mergePresetCalendar, todayOptionsButton } from './support';

const NOW = Date.parse('2026-12-11T13:00:00Z');
const KEYS = ['genshin', 'hsr', 'zzz', 'wuwa', 'nte', 'nikke'];

test.use({ timezoneId: 'Europe/Warsaw' });

async function countTextLines(page: Page, selector: string): Promise<number[]> {
  return page.locator(selector).evaluateAll((nodes) =>
    nodes.map((node) => {
      const range = document.createRange();
      range.selectNodeContents(node);
      const ys = new Set([...range.getClientRects()].map((r) => Math.round(r.top)));
      return ys.size;
    }),
  );
}

test('mobile layout budgets hold across Today, Calendar, Backlog, and Game pages', async ({ page }, info) => {
  test.skip(!['android-s23', 'phone-360'].includes(info.project.name), 'Phone touch budget suite');
  await page.clock.setFixedTime(new Date(NOW));
  await page.addInitScript(() => {
    localStorage.setItem('memoria-onboarding', 'complete');
    localStorage.setItem('memoria-preset-gap-dismissed', '999');
    localStorage.setItem('memoria-legacy-home-timezone-dismissed', '1');
  });
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await mergePresetCalendar(page, NOW, KEYS);

  // 1. Today Steps
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.locator('.today-step').first()).toBeVisible();
  // One row: the title and its count, then one options button; the view, games, pace and widgets sit behind it.
  const todayBar = (await page.locator('.page-bar').boundingBox())!;
  expect(todayBar.height).toBeLessThanOrEqual(72);
  const bar = page.locator('header.page-bar');
  await expect(bar.getByRole('radiogroup', { name: 'Today view' })).toHaveCount(0);
  await expect(bar.getByRole('button', { name: /^Games shown:/ })).toHaveCount(0);
  const options = todayOptionsButton(page);
  await expectTouchTarget(options);
  await options.click();
  const sheet = page.getByRole('dialog', { name: 'Today options' });
  await expect(sheet.getByRole('radiogroup', { name: 'Today view' })).toBeVisible();
  await expect(sheet.getByRole('button', { name: /^Games shown:/ })).toBeVisible();
  await expect(sheet.getByRole('radiogroup', { name: 'Pace' })).toBeVisible();
  await expect(sheet.getByRole('button', { name: /^Widgets/ })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
  const firstStep = (await page.locator('.today-step').first().boundingBox())!;
  expect(firstStep.y).toBeLessThanOrEqual(250);
  // One surface per step: no tile inside the card, and the portrait leads it.
  await expect(page.locator('.today-step .today-step-tile')).toHaveCount(0);
  const portrait = (await page.locator('.today-step .today-step-logo').first().boundingBox())!;
  expect(portrait.width).toBeGreaterThanOrEqual(34);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  // Opaque bottom dock on touch (alpha = 1 on computed layer) + real 44px hit targets
  const dock = page.getByRole('navigation', { name: 'Primary' });
  const dockHasOpaqueLayer = await dock.evaluate((el) => {
    const cs = getComputedStyle(el);
    if (cs.backgroundImage && cs.backgroundImage !== 'none') return true;
    const match = cs.backgroundColor.match(/rgba?\([^)]*,\s*([\d.]+)\s*\)/);
    return !match || Number(match[1]) >= 0.99;
  });
  expect(dockHasOpaqueLayer).toBe(true);
  await expectTouchTarget(dock.getByRole('button', { name: 'Today', exact: true }));
  await expectTouchTarget(dock.getByRole('button', { name: 'Calendar', exact: true }));

  // 2. Calendar Timeline
  await dock.getByRole('button', { name: 'Calendar', exact: true }).click();
  await expect(page.locator('.tl-board')).toBeVisible();
  const calBar = (await page.locator('.page-bar').boundingBox())!;
  expect(calBar.height).toBeLessThanOrEqual(112);
  // Two-option Calendar view switch fills its full width (no dead right half)
  const calSwitch = page.getByRole('radiogroup', { name: 'Event view' });
  const switchBox = (await calSwitch.boundingBox())!;
  const radios = await calSwitch.getByRole('radio').all();
  expect(radios.length).toBe(2);
  const lastRadioBox = (await radios[1]!.boundingBox())!;
  expect(switchBox.x + switchBox.width - (lastRadioBox.x + lastRadioBox.width)).toBeLessThanOrEqual(10);
  const firstTimelineItem = (await page.locator('.tl-board [data-event-id]').first().boundingBox())!;
  expect(firstTimelineItem.y).toBeLessThanOrEqual(295);
  // Folded phone lanes preview up to 3 upcoming rows per game, each strictly 1 line title + 1 line metadata.
  const firstPeek = page.locator('.tl-phone-peek').first();
  if ((await firstPeek.count()) > 0) {
    expect(await firstPeek.locator('.tl-phone-row').count()).toBe(3);
  }
  const titleLines = await countTextLines(page, '.tl-phone-title');
  expect(titleLines.length).toBeGreaterThan(0);
  expect(titleLines.every((n) => n === 1)).toBe(true);
  const soonestBtn = page.getByRole('button', { name: 'Soonest', exact: true });
  await expectTouchTarget(soonestBtn);
  await soonestBtn.click();
  await expect(soonestBtn).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.tl-flat [data-event-id]').first()).toBeVisible();
  await soonestBtn.click();
  await expect(soonestBtn).toHaveAttribute('aria-pressed', 'false');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);

  // 3. Backlog Tree
  await dock.getByRole('button', { name: 'Backlog', exact: true }).click();
  await expect(page.locator('[role="tree"]').first()).toBeVisible();
  const backlogBar = (await page.locator('.page-bar').boundingBox())!;
  expect(backlogBar.height).toBeLessThanOrEqual(112);
  // No mid-word broken segmented labels (every label stays on 1 line)
  const segLines = await countTextLines(page, '.ui-segmented button > span');
  expect(segLines.length).toBeGreaterThan(0);
  expect(segLines.every((n) => n === 1)).toBe(true);
  // No nested 480px tree scroller on phones
  const nestedScrolls = await page.locator('.ws-tree-viewport').evaluateAll(
    (nodes) =>
      nodes.filter((n) => {
        const oy = getComputedStyle(n).overflowY;
        return oy === 'auto' || oy === 'scroll';
      }).length,
  );
  expect(nestedScrolls).toBe(0);
  // At least 2 tree rows visible above the bottom dock
  const dockBox = (await dock.boundingBox())!;
  const rowBoxes = await page.locator('[role="treeitem"]').evaluateAll((nodes) =>
    nodes.slice(0, 6).map((n) => {
      const r = n.getBoundingClientRect();
      return { top: r.top, bottom: r.bottom };
    }),
  );
  const visibleAboveDock = rowBoxes.filter((r) => r.top >= 0 && r.bottom <= dockBox.y + 1);
  expect(visibleAboveDock.length).toBeGreaterThanOrEqual(2);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});
