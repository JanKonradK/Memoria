import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Locator, type Page } from '@playwright/test';
import { PRESETS, serversFor } from '@memoria/shared';
import { makeEvent } from '../../shared/test/helpers';
import { showTimeline } from './support';

const DAY = 86_400_000;

async function seedApp(page: Page) {
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
  const preset = PRESETS.find((item) => item.key === 'genshin')!;
  const server = serversFor('genshin')[0]!;
  await page.evaluate(
    async ({ preset, pick, eventSeed }) => {
      const { useApp, flushPersist } = await import(/* @vite-ignore */ '/src/store.ts');
      const store = useApp.getState();
      const gameId = store.addGameFromPreset(preset, pick);
      store.upsertEvent({ ...eventSeed, gameId });
      await flushPersist();
    },
    {
      preset,
      pick: { server: server.id, tz: server.tz },
      eventSeed: makeEvent({
        id: 'interaction-ev',
        gameId: 'genshin',
        name: 'Lantern Rite Trial',
        type: 'event',
        start: Date.now() - DAY,
        end: Date.now() + 3 * DAY,
        updatedAt: Date.now(),
      }),
    },
  );
  await page.reload();
  await page.waitForFunction(() => document.querySelector('nav[aria-label="Primary"]'));
}

async function seriousAxe(page: Page) {
  await page.waitForTimeout(200);
  const { violations } = await new AxeBuilder({ page })
    .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
    .analyze();
  return violations
    .filter((issue) => issue.impact === 'serious' || issue.impact === 'critical')
    .map((issue) => `${issue.id}: ${issue.nodes.map((node) => node.target.join(' ')).join(', ')}`);
}

async function longPressTouch(target: Locator, holdMs = 480) {
  const box = (await target.boundingBox())!;
  const x = box.x + box.width * 0.45;
  const y = box.y + box.height / 2;
  await target.evaluate(
    (node, { x, y }) => {
      node.dispatchEvent(
        new PointerEvent('pointerdown', {
          bubbles: true,
          cancelable: true,
          pointerId: 31,
          pointerType: 'touch',
          isPrimary: true,
          clientX: x,
          clientY: y,
        }),
      );
    },
    { x, y },
  );
  await target.page().waitForTimeout(holdMs);
  await target.evaluate(
    (node, { x, y }) => {
      node.dispatchEvent(
        new PointerEvent('pointerup', {
          bubbles: true,
          cancelable: true,
          pointerId: 31,
          pointerType: 'touch',
          isPrimary: true,
          clientX: x,
          clientY: y,
        }),
      );
    },
    { x, y },
  );
}

test('desktop right-click context menus work across Today, Backlog, Calendar, and Rail without tooltip leaks or overflow', async ({
  page,
}, info) => {
  test.skip(info.project.name !== 'desktop', 'Desktop right-click coverage');
  await seedApp(page);

  // 1. Today step: right-click -> Escape restores focus quietly; re-open -> Mark done works.
  const step = page.locator('.today-step[data-kind="task"]:not([data-done])').first();
  const stepKey = await step.getAttribute('data-step');
  await step.click({ button: 'right' });
  const stepMenu = page.getByRole('menu');
  await expect(stepMenu).toBeVisible();
  const menuBox = (await stepMenu.boundingBox())!;
  const viewport = page.viewportSize()!;
  expect(menuBox.x).toBeGreaterThanOrEqual(0);
  expect(menuBox.y).toBeGreaterThanOrEqual(0);
  expect(menuBox.x + menuBox.width).toBeLessThanOrEqual(viewport.width);
  expect(menuBox.y + menuBox.height).toBeLessThanOrEqual(viewport.height);

  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
  await expect(page.getByRole('tooltip')).toHaveCount(0);

  await step.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Mark done', exact: true }).click();
  await expect(page.locator(`.today-step[data-step="${stepKey}"]:not([data-done])`)).toHaveCount(0);

  // 2. Rail game: right-click -> Open drawer.
  const railGame = page.locator('.rail-game').first();
  await railGame.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Open drawer', exact: true }).click();
  const drawer = page.getByRole('dialog', { name: 'Genshin Impact' });
  await expect(drawer).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(drawer).toHaveCount(0);

  // 3. Calendar timeline bar: right-click -> Pin to top.
  await page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Calendar', exact: true })
    .click();
  await showTimeline(page);
  const bar = page.locator('.tl-bar[data-event-id="interaction-ev"]').first();
  await expect(bar).toBeVisible();
  await bar.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Pin to top', exact: true }).click();
  await expect(page.locator('.pinned-events')).toContainText('Lantern Rite Trial');

  // 4. Backlog TreeList: right-click row, zero nested buttons, Open details marks data-selected, passes Axe in dark & light.
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Backlog', exact: true }).click();
  const series = page.locator('[data-kind="series"]').first();
  await expect(series).toBeVisible();
  expect(await series.locator('button').count()).toBe(0);
  await series.click({ button: 'right' });
  await page.getByRole('menuitem', { name: 'Open details', exact: true }).click();
  await expect(series).toHaveAttribute('data-selected', 'true');
  expect(await seriousAxe(page)).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);

  await page.emulateMedia({ colorScheme: 'light' });
  await expect(page.getByRole('combobox', { name: 'Tree achievements' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth)).toBe(true);
});

test('touch long-press opens context menu without navigating, SwipeRow still works, and reduced motion leaves zero stuck menus', async ({
  page,
}, info) => {
  test.skip(info.project.name !== 'android-s23', 'Touch phone long-press & reduced-motion coverage');
  await seedApp(page);

  const step = page.locator('.today-step[data-kind="task"]:not([data-done])').first();
  await longPressTouch(step.locator('.today-step-open'));
  const menu = page.getByRole('menu');
  await expect(menu).toBeVisible();
  // Long press stayed on Today rather than navigating to the game page.
  await expect(page.getByRole('heading', { level: 1, name: 'Today', exact: true })).toBeVisible();
  await page.getByRole('menuitem', { name: 'Mark done', exact: true }).click();
  await expect(menu).toHaveCount(0);

  // Quick horizontal SwipeRow still marks next open step done without triggering context menu.
  const nextStep = page.locator('.today-step[data-kind="task"]:not([data-done])').first();
  const nextKey = await nextStep.getAttribute('data-step');
  const openArea = nextStep.locator('.today-step-open');
  const box = (await openArea.boundingBox())!;
  await openArea.evaluate(
    (node, { y, fromX, toX }) => {
      for (const [type, x] of [
        ['pointerdown', fromX],
        ['pointermove', (fromX + toX) / 2],
        ['pointermove', toX],
        ['pointerup', toX],
      ] as const) {
        node.dispatchEvent(
          new PointerEvent(type, {
            bubbles: true,
            cancelable: true,
            pointerId: 32,
            pointerType: 'touch',
            isPrimary: true,
            clientX: x,
            clientY: y,
          }),
        );
      }
    },
    { y: box.y + box.height / 2, fromX: box.x + box.width * 0.15, toX: box.x + box.width * 0.85 },
  );
  await expect(page.locator(`.today-step[data-step="${nextKey}"]:not([data-done])`)).toHaveCount(0);
  await expect(page.getByRole('menu')).toHaveCount(0);

  // Under reduced motion, long-press context menu and Escape exit cleanly without stuck overlays.
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Backlog', exact: true }).click();
  const series = page.locator('[data-kind="series"]').first();
  await longPressTouch(series);
  await expect(page.getByRole('menu')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('menu')).toHaveCount(0);
});
