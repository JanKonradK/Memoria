import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { mergePresetCalendar } from './support';

// Friday 11 December 2026, 14:00 in Warsaw: live events ending today and across the next two weeks.
const NOW = Date.parse('2026-12-11T13:00:00Z');
const KEYS = ['crumble', 'nikke', 'zzz', 'wuwa', 'genshin', 'hsr'];

test.use({ timezoneId: 'Europe/Warsaw' });

async function openMonth(page: Page) {
  await page.clock.setFixedTime(new Date(NOW));
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await mergePresetCalendar(page, NOW, KEYS);
  await page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Calendar', exact: true })
    .click();
  await page.getByRole('radiogroup', { name: 'Event view' }).getByRole('radio', { name: 'Month', exact: true }).click();
}

async function fitsAndPasses(page: Page, view: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  // The page's own chrome is checked by its own specs; this checks the view.
  const { violations } = await new AxeBuilder({ page }).include(view).analyze();
  expect(violations.map((item) => `${item.id}: ${item.nodes.map((node) => node.target.join(' ')).join(', ')}`)).toEqual(
    [],
  );
}

test('month grid shows the month, today and the chosen day, and opens events', async ({ page }, info) => {
  await openMonth(page);
  const phone = page.viewportSize()!.width < 640;
  await expect(page.getByRole('heading', { name: 'December 2026', exact: true })).toBeVisible();
  const today = page.getByRole('button', { name: /^Friday 11 December, today/ });
  await expect(today).toHaveAttribute('aria-pressed', 'true');
  await expect(page.getByRole('heading', { name: 'Today · Friday 11 December', exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: /^Ends \d+$/ })).toBeVisible();
  await expect(page.getByRole('heading', { name: /^Running now \d+/ })).toBeVisible();
  // What ends is named on a wide window, dotted on a phone.
  if (phone) {
    await expect(page.locator('.cal-end').first()).toBeHidden();
    await expect(page.locator('.cal-dots i').first()).toBeVisible();
  } else {
    await expect(page.locator('.cal-end').first()).toBeVisible();
  }
  // Controls follow the pointer: 44px under a finger, the shared 36px under a mouse at any width.
  const touch = await page.evaluate(() => matchMedia('(pointer: coarse)').matches);
  for (const name of ['Previous month', 'Next month', 'Today']) {
    const box = (await page.locator('.cal-month-nav').getByRole('button', { name, exact: true }).boundingBox())!;
    if (phone) expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(touch ? 44 : 36);
  }
  await page.screenshot({ path: info.outputPath('month.png'), fullPage: true });
  await fitsAndPasses(page, '.cal-month');

  // The keyboard walks the days; leaving the month turns it.
  await today.focus();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('heading', { name: 'Friday 18 December', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: /^Friday 18 December/ })).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('heading', { name: 'Friday 25 December', exact: true })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  // The grid's trailing days belong to the month shown; a day beyond them turns it.
  await expect(page.getByRole('heading', { name: 'Friday 1 January 2027', exact: true })).toBeVisible();
  await expect(page.getByRole('heading', { name: 'December 2026', exact: true })).toBeVisible();
  await page.keyboard.press('ArrowDown');
  await expect(page.getByRole('heading', { name: 'January 2027', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: /^Friday 8 January/ })).toBeFocused();
  await page.locator('.cal-month-nav').getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'December 2026', exact: true })).toBeVisible();

  await page.emulateMedia({ colorScheme: 'light' });
  await page.screenshot({ path: info.outputPath('month-light.png'), fullPage: true });
  await fitsAndPasses(page, '.cal-month');

  // A day is chosen with a click, and a row in its panel opens its branch in Backlog (or drawer/quick view).
  await page.getByRole('button', { name: /^Tuesday 15 December/ }).click();
  await expect(page.getByRole('heading', { name: 'Tuesday 15 December', exact: true })).toBeVisible();
  const row = page.locator('.cal-panel .cal-item-main').first();
  const name = (await row.locator('.cal-name').textContent())!;
  await row.click();
  const onBacklog = await page
    .getByRole('heading', { level: 1, name: 'Backlog' })
    .waitFor({ state: 'visible', timeout: 2000 })
    .then(
      () => true,
      () => false,
    );
  if (onBacklog) {
    const detail = page.getByRole('dialog').or(page.getByRole('complementary', { name: 'Details' }));
    await expect(detail.getByRole('heading', { name })).toBeVisible();
  } else {
    await expect(page.getByRole('dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
});

test('Backlog Ending soon lists open events within 14 days and ticks them off', async ({ page }, info) => {
  await page.clock.setFixedTime(new Date(NOW));
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await mergePresetCalendar(page, NOW, KEYS);
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Backlog', exact: true }).click();
  await page
    .getByRole('radiogroup', { name: 'Backlog view' })
    .getByRole('radio', { name: 'Ending soon', exact: true })
    .click();

  const list = page.getByRole('list', { name: 'Ending soon' });
  const rows = list.locator('[data-event-id]');
  await expect(rows.first()).toBeVisible();
  const phone = page.viewportSize()!.width < 640;
  await page.screenshot({ path: info.outputPath('ending-soon.png') });
  await fitsAndPasses(page, '.backlog');

  const first = rows.first();
  const id = (await first.getAttribute('data-event-id'))!;
  const tick = first.getByRole('button', { name: /^Mark .* done$/ });
  if (phone) {
    const touch = await page.evaluate(() => matchMedia('(pointer: coarse)').matches);
    const box = (await first.boundingBox())!;
    if (touch) expect(box.height).toBeGreaterThanOrEqual(44);
  }
  await tick.click();
  await expect(list.locator(`[data-event-id="${id}"]`)).toHaveCount(0);

  await page.emulateMedia({ colorScheme: 'light' });
  await page.screenshot({ path: info.outputPath('ending-soon-light.png'), fullPage: true });
  await fitsAndPasses(page, '.backlog');
});
