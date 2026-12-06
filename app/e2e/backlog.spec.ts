import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { PRESETS, serversFor } from '@memoria/shared';

async function seedGenshin(page: Page) {
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
  const preset = PRESETS.find((item) => item.key === 'genshin')!;
  const server = serversFor('genshin')[0]!;
  await page.evaluate(
    async ({ preset, pick }) => {
      const { useApp, flushPersist } = await import(/* @vite-ignore */ '/src/store.ts');
      const store = useApp.getState();
      const gameId = store.addGameFromPreset(preset, pick);
      const now = Date.now();
      store.upsertEvent({
        gameId,
        name: 'Ley Line Overflow',
        type: 'event',
        sourceKey: 'seed:genshin:7.2-ley-line-overflow',
        start: now - 86_400_000,
        end: now + 7 * 86_400_000,
      });
      await flushPersist();
    },
    { preset, pick: { server: server.id, tz: server.tz } },
  );
  await page.reload();
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
}

async function seriousAxe(page: Page) {
  await page.waitForTimeout(300);
  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze();
  return violations
    .filter((issue) => issue.impact === 'serious' || issue.impact === 'critical')
    .map((issue) => `${issue.id}: ${issue.nodes.map((node) => node.target.join(' ')).join(', ')}`);
}

test('Backlog tree renders 4-game lanes, Active now strip, covering ticks with Undo, zoom, peek, drawer, and passes Axe', async ({
  page,
}, info) => {
  test.skip(!['desktop', 'android-s23'].includes(info.project.name), 'Desktop two-pane and phone sheet layouts');
  await seedGenshin(page);
  const nav = page.getByRole('navigation', { name: 'Primary' });
  await nav.getByRole('button', { name: 'Backlog', exact: true }).click();
  await expect(page.getByRole('heading', { level: 1, name: 'Backlog' })).toBeVisible();

  // All 3 default lanes appear and passive bonuses live in Active now without checkboxes.
  for (const lane of ['Story', 'This patch', 'Endgame']) {
    await expect(page.getByRole('heading', { name: new RegExp(`^${lane}`) })).toBeVisible();
  }
  const active = page.getByRole('list', { name: 'Active now' });
  await expect(active).toContainText('Ley Line Overflow');
  await expect(active.locator('[role="checkbox"], input[type="checkbox"]')).toHaveCount(0);

  // Dark-mode accessibility + viewport fit.
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(await seriousAxe(page)).toEqual([]);
  await page.screenshot({ path: info.outputPath('backlog-dark.png') });

  // Open the first Story series, tick a multi-part quest (covering mark), expand it, and untick one part (fan-out + Undo).
  const series = page.locator('[data-kind="series"]').first();
  await series.locator('.ws-tree-twisty').click();
  const quest = page
    .locator('[data-kind="quest"]')
    .filter({ has: page.locator('.ws-tree-progress') })
    .first();
  await quest.locator('.ws-tree-tick').click();
  await expect(quest).toHaveAttribute('data-status', 'done');
  await quest.locator('.ws-tree-twisty').click();
  const part = page.locator('[data-kind="part"]').first();
  await expect(part).toBeVisible();
  await part.locator('.ws-tree-tick').click();
  const undoToast = page.getByRole('status').filter({ hasText: 'reopened' });
  await expect(undoToast).toBeVisible();
  await undoToast.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(quest).toHaveAttribute('data-status', 'done');

  // Peek on wide desktop vs sheet on phone, and Zoom in / Breadcrumb back out.
  const wide = (page.viewportSize()?.width ?? 0) >= 900;
  await series.click();
  if (wide) {
    const details = page.getByRole('complementary', { name: 'Details' });
    await expect(details).toBeVisible();
    await details.getByRole('button', { name: 'Zoom in', exact: true }).click();
  } else {
    const sheet = page.getByRole('dialog');
    await expect(sheet).toBeVisible();
    await sheet.getByRole('button', { name: 'Zoom in', exact: true }).click();
    await expect(sheet).toHaveCount(0);
  }
  const crumbs = page.getByRole('navigation', { name: 'Breadcrumb' });
  await expect(crumbs).toBeVisible();
  await crumbs.getByRole('button').first().click();
  await expect(crumbs).toHaveCount(0);

  // Scope chip reveals GameStrip and opens the 3-section GameDrawer.
  await page.getByRole('button', { name: /^Games shown:/ }).click();
  await page.getByRole('menuitemradio', { name: /^Genshin Impact/ }).click();
  await expect(page.getByRole('group', { name: 'Genshin Impact at a glance' })).toBeVisible();
  await page.getByRole('button', { name: 'Drawer', exact: true }).click();
  const drawer = page.getByRole('dialog', { name: 'Genshin Impact' });
  for (const section of ['Resources', 'Pulls', 'Codes & news']) {
    await expect(drawer.getByRole('radio', { name: section, exact: true })).toBeVisible();
  }
  await page.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);

  // Light-mode accessibility + screenshot.
  await page.emulateMedia({ colorScheme: 'light' });
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect(await seriousAxe(page)).toEqual([]);
  await page.screenshot({ path: info.outputPath('backlog-light.png') });
});
