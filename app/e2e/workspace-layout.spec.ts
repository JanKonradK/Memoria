import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { addFromShell, closeGuide, openGame } from './support';

async function addGames(page: Page) {
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  for (const [index, name, short] of [
    [0, 'Genshin Impact', 'Genshin'],
    [1, 'Honkai: Star Rail', 'HSR'],
    [2, 'Neverness to Everness', 'NTE'],
  ] as const) {
    if (index === 0) await page.getByRole('button', { name: 'Add a game' }).click();
    else {
      await addFromShell(page, 'Add game');
    }
    await page.getByRole('button', { name: new RegExp(name) }).click();
    // No server is chosen for you: pick the game's first one.
    await page.getByRole('combobox', { name: 'Server' }).click();
    await page.getByRole('option').nth(1).click();
    await page.getByRole('button', { name: `Add ${short}`, exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
  }
}

test('shared game focus and event editing work at every size', async ({ page }, testInfo) => {
  await addGames(page);
  await expect(page.getByRole('group', { name: 'Games shown' })).toHaveCount(0);
  await openGame(page, 'Genshin Impact');
  const workspace = page.getByRole('region', { name: 'Genshin Impact focus workspace' });
  await expect(workspace).toBeVisible();
  await expect(workspace).not.toHaveClass(/\bcard-shell\b/);
  await expect(page.getByRole('group', { name: 'Games shown' })).toHaveCount(0);
  await expect(
    page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }),
  ).toHaveCount(1);
  await expect(workspace.getByRole('button', { name: 'Edit Genshin Impact', exact: true })).toHaveCount(1);
  expect(
    (await new AxeBuilder({ page }).analyze()).violations.filter((issue) =>
      ['serious', 'critical'].includes(issue.impact ?? ''),
    ),
  ).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  await page.screenshot({ path: testInfo.outputPath('game-page.png') });
  await page.getByRole('button', { name: 'Calendar', exact: true }).click();
  // Opening a game never filters the Calendar (F4): every game's logo stays pressed.
  if (page.viewportSize()!.width < 1024) await page.getByRole('button', { name: 'Choose games', exact: true }).click();
  const shown = page.getByRole('group', { name: 'Games shown' }).getByRole('button');
  await expect(shown).toHaveCount(3);
  for (const toggle of await shown.all()) await expect(toggle).toHaveAttribute('aria-pressed', 'true');
  await page.getByRole('radio', { name: 'Month', exact: true }).click();
  await addFromShell(page, 'Event');
  await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Review window');
  await page.getByRole('textbox', { name: 'Notes', exact: true }).fill('Keep these notes.');
  await page.getByRole('button', { name: 'End 3 days after start', exact: true }).click();
  await page.getByRole('button', { name: 'Add event', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Backlog', exact: true }).click();
  await page
    .getByRole('radiogroup', { name: 'Backlog view' })
    .getByRole('radio', { name: 'By deadline', exact: true })
    .click();
  await page.locator('.backlog-day .ws-row-main').filter({ hasText: 'Review window' }).first().click();
  await page.getByRole('button', { name: 'Open editor', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Edit event' })).toBeVisible();
  await expect(page.getByRole('textbox', { name: 'Notes', exact: true })).toHaveValue('Keep these notes.');
  const start = await page.getByLabel('Starts', { exact: true }).inputValue();
  await page.getByLabel('Ends', { exact: true }).fill(start);
  await expect(page.getByRole('alert')).toContainText('end must be after');
  await expect(page.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
  await page.getByRole('button', { name: 'End 7 days after start', exact: true }).click();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Edit event' })).toHaveCount(0);
  if ((await page.getByRole('dialog').count()) > 0) await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.screenshot({ path: testInfo.outputPath('timeline-list.png') });
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await expect(page.getByRole('group', { name: 'Games shown' })).toHaveCount(0);
  await page.getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Today', exact: true })).toBeVisible();
  await expect(page.getByRole('region', { name: 'Genshin Impact focus workspace' })).toHaveCount(0);
  await expect(page.getByRole('group', { name: 'Games shown' })).toHaveCount(0);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('skipping first-run setup persists and shows the guide once', async ({ page }, testInfo) => {
  test.skip(!['desktop', 'mobile-390'].includes(testInfo.project.name), 'First run at desktop and phone sizes');
  await page.goto('/');
  await page.getByRole('button', { name: 'Skip for now', exact: true }).click();
  await closeGuide(page);
  await expect(page.getByRole('group', { name: 'Games shown' })).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Add a game' })).toBeVisible();
  await page.reload();
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Add a game' })).toBeVisible();
  await expect(page.getByRole('dialog')).toHaveCount(0);
});
