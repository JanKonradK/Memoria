import AxeBuilder from '@axe-core/playwright';
import { expect, test } from '@playwright/test';
import { mergePresetCalendar } from './support';

// Wednesday 18 November 2026, 14:00 in Warsaw.
const NOW = Date.parse('2026-11-18T13:00:00Z');

test.use({ timezoneId: 'Europe/Warsaw' });

test('Backlog By deadline groups open deadlines by day, ticks them off, and Calendar keeps its view', async ({
  page,
}, info) => {
  await page.clock.setFixedTime(new Date(NOW));
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  const nav = page.getByRole('navigation', { name: 'Primary' });
  await nav.getByRole('button', { name: 'Today', exact: true }).click();
  await mergePresetCalendar(page, NOW, ['crumble', 'nikke', 'zzz', 'wuwa', 'genshin', 'hsr']);
  await nav.getByRole('button', { name: 'Backlog', exact: true }).click();
  await page
    .getByRole('radiogroup', { name: 'Backlog view' })
    .getByRole('radio', { name: 'By deadline', exact: true })
    .click();

  const days = page.locator('.backlog-day');
  await expect(days.first()).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  const darkAxe = await new AxeBuilder({ page }).include('.backlog').analyze();
  expect(darkAxe.violations.map((item) => item.id)).toEqual([]);
  await page.screenshot({ path: info.outputPath('deadlines.png') });

  // A tick finishes the event and removes it from open deadlines.
  const firstRow = days.first().locator('[data-event-id]').first();
  const id = (await firstRow.getAttribute('data-event-id'))!;
  await firstRow.getByRole('button', { name: /^Mark .* done$/ }).click();
  await expect(page.locator(`[data-event-id="${id}"]`)).toHaveCount(0);

  // Clicking a deadline row shows details and Open editor opens Edit event.
  const nextRow = page.locator('.backlog-day [data-event-id]').first();
  const name = (await nextRow.locator('.ws-row-title').textContent())!;
  await nextRow.locator('.ws-row-main').click();
  await page.getByRole('button', { name: 'Open editor', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Edit event' })).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Name', exact: true })).toHaveValue(name);
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog', { name: 'Edit event' })).toHaveCount(0);
  if ((await page.getByRole('dialog').count()) > 0) await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);

  await page.emulateMedia({ colorScheme: 'light' });
  await page.evaluate(() => window.scrollTo({ top: 0, behavior: 'instant' }));
  await page.screenshot({ path: info.outputPath('deadlines-light.png') });
  const lightAxe = await new AxeBuilder({ page }).include('.backlog').analyze();
  expect(lightAxe.violations.map((item) => item.id)).toEqual([]);

  // Calendar keeps its chosen view (Month) and scroll position across routes.
  await nav.getByRole('button', { name: 'Calendar', exact: true }).click();
  const views = page.getByRole('radiogroup', { name: 'Event view' });
  await views.getByRole('radio', { name: 'Month', exact: true }).click();
  await expect(views.getByRole('radio', { name: 'Month', exact: true })).toHaveAttribute('data-state', 'on');
  const scrollPosition = await page.evaluate(() => {
    window.scrollTo({ top: 240, behavior: 'instant' });
    return window.scrollY;
  });
  for (const route of ['Settings', 'Calendar']) {
    const box = (await nav.getByRole('button', { name: route, exact: true }).boundingBox())!;
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
  }
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeCloseTo(scrollPosition, 0);
  await expect(views.getByRole('radio', { name: 'Month', exact: true })).toHaveAttribute('data-state', 'on');
});
