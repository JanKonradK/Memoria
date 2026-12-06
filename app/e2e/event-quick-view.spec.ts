import { expect, test } from '@playwright/test';
import { openGame, openSettings, calendarAxe, showTimeline } from './support';
import { emptyState } from '@memoria/shared';
import { makeEvent, makeGame } from '../../shared/test/helpers';

test('an event quick view lets you pin, track progress, edit, and tick it off', async ({ page }, info) => {
  test.skip(!['desktop', 'android-s23'].includes(info.project.name), 'Desktop dialog and phone sheet');
  const now = Date.now();
  const day = 86_400_000;
  const game = makeGame({ id: 'quick-game', name: 'Quick view game', updatedAt: now });
  const state = {
    ...emptyState(),
    games: [game],
    events: [
      makeEvent({
        id: 'quick-event',
        gameId: game.id,
        name: 'Anniversary story',
        type: 'event',
        parts: 3,
        notes: 'Three chapters.',
        start: now - 2 * day,
        end: now + 20 * day,
        updatedAt: now,
      }),
    ],
  };
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await openSettings(page, 'Data');
  await page.locator('input[type="file"]').setInputFiles({
    name: 'quick-view.json',
    mimeType: 'application/json',
    buffer: Buffer.from(JSON.stringify(state)),
  });
  await page.getByRole('button', { name: 'Merge backup', exact: true }).click();
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await openGame(page, 'Quick view game');

  await page.getByRole('button', { name: /Anniversary story/ }).click();
  const view = page.getByRole('dialog', { name: 'Anniversary story' });
  await expect(view).toBeVisible();
  // The quick view is not the editor: nothing to type into.
  await expect(view.getByRole('textbox')).toHaveCount(0);
  await expect(view.getByText('Three chapters.')).toBeVisible();
  for (const name of ['Edit', 'Pin', 'Mark done']) {
    await expect(view.getByRole('button', { name, exact: true })).toBeInViewport();
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  // Scan the settled sheet, not a frame of its entrance fade.
  await expect(view.locator('..')).toHaveCSS('transform', 'none');
  await page.waitForTimeout(400);
  expect(await calendarAxe(page)).toEqual([]);
  await page.screenshot({ path: info.outputPath('event-quick-view.png') });

  await view.getByRole('button', { name: 'Pin', exact: true }).click();
  await expect(view.getByRole('button', { name: 'Pinned', exact: true })).toHaveAttribute('aria-pressed', 'true');
  const status = view.getByRole('radiogroup', { name: 'Anniversary story progress' });
  await status.getByRole('radio', { name: 'Partly done', exact: true }).click();
  await expect(status.getByRole('radio', { name: 'Partly done', exact: true })).toBeChecked();
  await page.keyboard.press('Escape');
  await expect(view).toHaveCount(0);

  // Calendar marks the pinned bar and exposes the pinned chip to reopen quick view.
  await page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Calendar', exact: true })
    .click();
  await showTimeline(page);
  await expect(page.locator('[data-event-id="quick-event"] [data-event-bar]')).toHaveAttribute('data-pinned', 'true');

  const chip = page.locator('[data-pinned-chip="quick-event"]');
  await chip.click();
  await view.getByRole('button', { name: 'Edit', exact: true }).click();
  await expect(page.getByRole('dialog', { name: 'Edit event' }).getByRole('textbox', { name: 'Name' })).toHaveValue(
    'Anniversary story',
  );
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);

  await chip.click();
  await view.getByRole('button', { name: 'Mark done', exact: true }).click();
  // Marking done is the last thing you do in the quick view, so it closes.
  await expect(view).toHaveCount(0);
});
