import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';
import { addFromShell, addGameFromRail, closeGuide, gameRow, openGame, openSettings, showTodayGames } from './support';

async function expectNoPageOverflow(page: Page) {
  const overflow = await page.evaluate(() => ({
    viewport: window.innerWidth,
    document: document.documentElement.scrollWidth,
  }));
  expect(
    overflow.document,
    `document width ${overflow.document}px should fit ${overflow.viewport}px`,
  ).toBeLessThanOrEqual(overflow.viewport);
}

async function expectNoSeriousAccessibilityViolations(page: Page) {
  // Audit the settled UI, not a partially transparent Framer Motion entrance frame.
  await page.waitForTimeout(500);
  const results = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  expect(results.violations.filter((violation) => ['serious', 'critical'].includes(violation.impact ?? ''))).toEqual(
    [],
  );
}

/**
 * Document structure, which the check above cannot see: `heading-order` is
 * `moderate` impact so the serious/critical filter drops it, and
 * `page-has-heading-one` / `landmark-one-main` are best-practice rules that
 * `withTags(['wcag2a', …])` never runs. Every route missing an h1 was invisible
 * to this suite.
 */
async function expectSoundDocumentStructure(page: Page) {
  await page.waitForTimeout(500);
  const results = await new AxeBuilder({ page })
    .withRules(['page-has-heading-one', 'heading-order', 'landmark-one-main'])
    .analyze();
  expect(results.violations.map((violation) => violation.id)).toEqual([]);
}

async function expectTimelineTicksToFit(page: Page) {
  await page
    .getByRole('radiogroup', { name: 'Event view' })
    .getByRole('radio', { name: 'Timeline', exact: true })
    .click();
  const scale = page.locator('[data-timeline-scale]');
  const ticks = page.locator('[data-timeline-tick]');
  await expect(ticks.filter({ visible: true }).first()).toBeVisible();
  const geometry = await scale.evaluate((element) => {
    const scaleBox = element.getBoundingClientRect();
    const tickBoxes = [...element.querySelectorAll<HTMLElement>('[data-timeline-tick]')].map((tick) => {
      const box = tick.getBoundingClientRect();
      return { left: box.left, right: box.right };
    });
    return { left: scaleBox.left, right: scaleBox.right, ticks: tickBoxes };
  });

  expect(geometry.ticks.length).toBeGreaterThanOrEqual(2);
  expect(geometry.ticks[0]!.left).toBeGreaterThanOrEqual(geometry.left - 0.5);
  expect(geometry.ticks.at(-1)!.right).toBeLessThanOrEqual(geometry.right + 0.5);
  for (let index = 1; index < geometry.ticks.length; index++) {
    expect(geometry.ticks[index - 1]!.right).toBeLessThanOrEqual(geometry.ticks[index]!.left + 0.5);
  }
}

/** Adding starts where the thing lives; see addFromShell. */
async function openAddMenu(page: Page, item: 'Add game' | 'Event' | 'Reminder') {
  await addFromShell(page, item);
}

async function addPreset(page: Page, name: string, short: string, first = false) {
  const allGames = page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Today', exact: true });
  if (await allGames.isVisible()) await allGames.click();
  if (first) await page.getByRole('button', { name: 'Add a game' }).click();
  else await openAddMenu(page, 'Add game');
  await expect(page.getByRole('dialog', { name: 'Add a game' })).toBeVisible();
  await page.getByRole('button', { name: new RegExp(name) }).click();
  // No server is chosen for you: pick the game's first one.
  await page.getByRole('combobox', { name: 'Server' }).click();
  await page.getByRole('option').nth(1).click();
  await page.getByRole('button', { name: `Add ${short}` }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  // Its row opens the game's page, at every width.
  await showTodayGames(page);
  await gameRow(page, name).click();
  await expect(page.getByRole('heading', { name, exact: true })).toBeVisible();
}

async function addGenshin(page: Page) {
  await addPreset(page, 'Genshin Impact', 'Genshin', true);
}

test.beforeEach(async ({ page }) => {
  // Every test below starts from the dashboard, so skip first-run onboarding.
  // The onboarding screen itself is covered by its own test.
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Add a game' })).toBeVisible();
});

test('first run sets up games, then shows hints in place, and fits the viewport', async ({ page }) => {
  await page.addInitScript(() => localStorage.removeItem('memoria-onboarding'));
  await page.goto('/');
  await expect(page.getByRole('heading', { name: 'Which games do you play?' })).toBeVisible();
  await expectNoPageOverflow(page);
  await expectNoSeriousAccessibilityViolations(page);
  await page.getByRole('button', { name: /Genshin Impact/ }).click();
  await page.getByRole('button', { name: /^Next/ }).click();
  await expect(page.getByRole('heading', { name: 'Where do you play?' })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Create dashboard', exact: true })).toBeDisabled();
  await page.getByRole('button', { name: 'Add a Genshin Impact account on Europe' }).click();
  await page.getByRole('button', { name: 'Add a Genshin Impact account on Asia' }).click();
  await page.getByLabel('Genshin Impact account 1 nickname').fill('Main');
  await expectNoPageOverflow(page);
  await expectNoSeriousAccessibilityViolations(page);
  // No look step: a first run is for games; looks wait in Settings.
  await expect(page.getByText('Step 2 of 2')).toBeVisible();
  await page.getByRole('button', { name: 'Create dashboard' }).click();
  // Setup ends on the guide; closed, the app is all there is.
  await closeGuide(page);
  await page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Calendar', exact: true })
    .click();
  await expectNoPageOverflow(page);
  await expectNoSeriousAccessibilityViolations(page);
});

test('empty app is accessible and fits the viewport', async ({ page }) => {
  // Each page has its own sticky bar; the rail is the navigation.
  const pageBar = page.locator('header.page-bar');
  await expect(pageBar).toBeVisible();
  await expect.poll(() => pageBar.evaluate((bar) => getComputedStyle(bar).position)).toBe('sticky');
  await expect(page.getByRole('button', { name: 'Today', exact: true })).toHaveAttribute('aria-current', 'page');
  await expectNoPageOverflow(page);
  await expectNoSeriousAccessibilityViolations(page);
  await expectSoundDocumentStructure(page);

  await page.getByRole('button', { name: 'Calendar', exact: true }).click();
  await expect(page.getByRole('heading', { name: 'Calendar', level: 1 })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Calendar', exact: true })).toHaveAttribute('aria-current', 'page');
  await expectNoPageOverflow(page);
  await expectSoundDocumentStructure(page);

  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  // exact: the accordion section triggers are headings too ("Expand Data settings" etc.)
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await expect(page.getByRole('button', { name: 'Settings', exact: true })).toHaveAttribute('aria-current', 'page');
  await expectNoPageOverflow(page);
  await expectSoundDocumentStructure(page);
});

test('game dashboard and editor remain usable at narrow widths', async ({ page }) => {
  await addGenshin(page);
  await expectNoPageOverflow(page);

  // Tracking rules live in Settings; the card Edit button changes its layout.
  await openSettings(page, 'Games');
  await page.getByRole('button', { name: 'Game settings for Genshin Impact' }).click();
  const dialog = page.getByRole('dialog', { name: 'Genshin Impact' });
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('heading', { name: 'Resources' })).toBeVisible();
  await expect(dialog.getByRole('combobox', { name: 'Server' })).toBeVisible();
  // Only the selected tab's panel is mounted, and quick spends sit under Resets & resources.
  // By role: the section heading and the "Add quick spend" button share text.
  await dialog.getByRole('heading', { name: 'Quick spend' }).scrollIntoViewIfNeeded();
  // Genshin ships Domain −20; this adds a spend of its own.
  await dialog.getByPlaceholder('Label, e.g. Domain').fill('Ley line');
  await dialog.getByRole('button', { name: 'Add quick spend' }).click();
  await expectNoPageOverflow(page);
  await expectNoSeriousAccessibilityViolations(page);
  await dialog.getByRole('tab', { name: 'Game', exact: true }).click();
  await expect(dialog.getByRole('button', { name: 'Delete game…' })).toBeVisible();
  await expectNoSeriousAccessibilityViolations(page);

  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await page.getByRole('button', { name: 'Today', exact: true }).click();
  const openControls = gameRow(page, 'Genshin Impact');
  if (await openControls.isVisible()) await openControls.click();
  await expect(page.getByRole('button', { name: /Domain -20/ })).toBeVisible();
  await expect(page.getByRole('button', { name: /Ley line -20/ })).toBeVisible();
  const timer = page.getByRole('button', { name: 'Crystalfly Trap: mark collected and resent' });
  await timer.scrollIntoViewIfNeeded();
  await expect(timer).toBeVisible();

  const resin = page.getByLabel('Original Resin current value');
  await resin.fill('0');
  await resin.blur();
  // On touch the steppers appear once the reading is reached for.
  await resin.focus();
  await page.getByRole('button', { name: 'Decrease Original Resin' }).click();
  await expect(resin).toHaveValue('0');

  const bossRow = page.getByRole('button', { name: /Weekly Bosses ×3: 0 of 3 done/ });
  await bossRow.scrollIntoViewIfNeeded();
  await bossRow.click();
  await expect(page.getByRole('button', { name: /Weekly Bosses ×3: 1 of 3 done/ })).toBeVisible();

  await addPreset(page, 'Honkai: Star Rail', 'HSR');
  await page.getByRole('heading', { name: 'Honkai: Star Rail', exact: true }).scrollIntoViewIfNeeded();
  // The reserve always shows; there is no summary line to open.
  await expect(page.getByLabel(/Reserved Trailblaze Power for Trailblaze Power/)).toBeVisible();

  const allGames = page
    .getByRole('navigation', { name: 'Primary' })
    .getByRole('button', { name: 'Today', exact: true });
  if (await allGames.isVisible()) await allGames.click();
  await openAddMenu(page, 'Add game');
  await page.getByRole('button', { name: /Neverness to Everness/ }).click();
  await page.locator('label:has-text("City Stamina cap") input').fill('100');
  await page.getByRole('combobox', { name: 'Server' }).click();
  await page.getByRole('option').nth(1).click();
  await page.getByRole('button', { name: 'Add NTE' }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  // A new game opens the same page at every width.
  const openNte = gameRow(page, 'Neverness to Everness');
  if (await openNte.isVisible()) await openNte.click();
  await expect(page.getByRole('heading', { name: 'Neverness to Everness', exact: true })).toBeVisible();
});

test('tabs, timeline controls, and settings fit after adding a game', async ({ page }) => {
  await addGenshin(page);

  await page.getByRole('button', { name: 'Calendar', exact: true }).click();
  await expectNoPageOverflow(page);
  // The 7d/40d control is retired: the window is fixed at 40 days, so the only
  // thing left to hold is that the ruler still fits whatever width it is given.
  await expectTimelineTicksToFit(page);
  await expect(page.getByRole('radiogroup', { name: 'Timeline range' })).toHaveCount(0);
  await openAddMenu(page, 'Event');
  await expect(page.getByRole('dialog', { name: 'New event' })).toBeVisible();
  await page.keyboard.press('Escape');

  await openSettings(page, 'Appearance');
  // The theme follows the device until one is chosen, and then stays chosen.
  const theme = page.getByRole('radiogroup', { name: 'Theme' });
  await expect(theme.getByRole('radio', { name: 'Device', exact: true })).toBeChecked();
  await page.emulateMedia({ colorScheme: 'light' });
  await expect.poll(() => page.locator('html').getAttribute('data-theme')).toBe('light');
  await theme.getByRole('radio', { name: 'Dark', exact: true }).click();
  await expect.poll(() => page.locator('html').getAttribute('data-theme')).toBe('dark');
  await expect
    .poll(() =>
      page.evaluate(() => JSON.parse(localStorage.getItem('memoria-ui') || '{}')?.state?.themePreference as string),
    )
    .toBe('dark');
  await page.reload();
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await page.emulateMedia({ colorScheme: 'dark' });
  await expectNoPageOverflow(page);

  await openSettings(page, 'Games');
  const gameSettings = page.getByRole('region', { name: 'Games' });
  await expect(gameSettings.getByText('Genshin Impact', { exact: true })).toBeVisible();
  await gameSettings.getByRole('button', { name: 'Game settings for Genshin Impact' }).click();
  await expect(page.getByRole('dialog', { name: 'Genshin Impact' })).toBeVisible();
});

test('wide Today opens integrated game pages while timeline bars stay in scale', async ({ page }, testInfo) => {
  test.skip(testInfo.project.name !== 'desktop-16x9', '16:9 desktop layout check');

  await addGenshin(page);
  await addPreset(page, 'Honkai: Star Rail', 'HSR');
  await addPreset(page, 'Zenless Zone Zero', 'ZZZ');
  await addPreset(page, 'Wuthering Waves', 'WuWa');
  await addPreset(page, 'Neverness to Everness', 'NTE');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await showTodayGames(page);

  const cards = page.locator('[data-roster-game]');
  await expect(cards).toHaveCount(5);
  const restingOrder = await page
    .locator('[data-roster-game]')
    .evaluateAll((buttons) => buttons.map((button) => button.getAttribute('data-roster-game')));
  const starRailTrigger = gameRow(page, 'Honkai: Star Rail');
  await openGame(page, 'Honkai: Star Rail');
  const workspace = page.getByRole('region', { name: 'Honkai: Star Rail focus workspace' });
  await expect(workspace).toBeVisible();
  await expect(workspace).not.toHaveClass(/card-shell/);
  await expect(page.getByRole('combobox', { name: 'Filter by game' })).toHaveCount(0);
  await expectNoPageOverflow(page);
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(starRailTrigger).toBeFocused();
  await expect(cards).toHaveCount(5);
  expect(
    await page
      .locator('[data-roster-game]')
      .evaluateAll((buttons) => buttons.map((button) => button.getAttribute('data-roster-game'))),
  ).toEqual(restingOrder);
  await expectNoPageOverflow(page);

  await page.getByRole('button', { name: 'Calendar', exact: true }).click();
  // Importing the bundled feed is automatic on load, so the seeded lane is
  // present without anything being pressed. The button it replaced is gone.
  await expect(page.getByRole('button', { name: /^Import \d+$/ })).toHaveCount(0);
  await expect(page.getByText('Neverness to Everness', { exact: true }).first()).toBeVisible();
  const outOfScale = await page.locator('[data-event-bar]').evaluateAll(
    (bars) =>
      bars.filter((bar) => {
        const barBox = bar.getBoundingClientRect();
        const rowBox = bar.parentElement!.getBoundingClientRect();
        return barBox.left < rowBox.left - 0.5 || barBox.right > rowBox.right + 0.5;
      }).length,
  );
  expect(outOfScale).toBe(0);
  await expectNoPageOverflow(page);

  // Switching to Month fits the width the rail leaves.
  await page.getByRole('radio', { name: 'Month', exact: true }).click();
  await expect(page.getByRole('radio', { name: 'Month', exact: true })).toHaveAttribute('data-state', 'on');
  await expectNoPageOverflow(page);
});

test('tabs cross-slide without spilling the page sideways', async ({ page }) => {
  await addGenshin(page);

  for (const [route, heading] of [
    ['Calendar', 'Calendar'],
    ['Settings', 'Settings'],
    ['Today', 'Today'],
  ] as const) {
    await page.getByRole('button', { name: route, exact: true }).click();
    await expect(page.getByRole('button', { name: route, exact: true })).toHaveAttribute('aria-current', 'page');
    // Measured DURING the transition, not after it: the outgoing page is still
    // mounted and translated, which is exactly when a missing overflow clip
    // would show up as a horizontal scrollbar.
    await expectNoPageOverflow(page);
    await expect(page.getByRole('heading', { name: heading, exact: true })).toBeAttached();
    await expectNoPageOverflow(page);
  }
});

test('the rail opens Add game as a sheet that takes focus and gives it back', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  const add = await addGameFromRail(page);
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  await expect.poll(() => dialog.evaluate((node) => node.contains(document.activeElement))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(add).toBeFocused();
});

test('upright, the rail is a dock along the bottom with 44px targets that tracks each route', async ({ page }) => {
  const viewport = page.viewportSize()!;
  test.skip(viewport.width > viewport.height, 'The bottom dock is for tall screens');
  await addGenshin(page);
  const nav = page.getByRole('navigation', { name: 'Primary' });
  for (const route of ['Calendar', 'Backlog', 'Today', 'Settings']) {
    await nav.getByRole('button', { name: route, exact: true }).click();
    const selected = nav.getByRole('button', { name: route, exact: true });
    await expect(selected).toHaveAttribute('aria-current', 'page');
    await expect(page.getByRole('heading', { level: 1, name: route, exact: true })).toBeVisible();
    // The dock floats over the bottom edge, clear of every side, and stays there as the page scrolls.
    await page.evaluate(() => window.scrollTo({ top: 400, behavior: 'instant' }));
    const dock = (await nav.boundingBox())!;
    expect(dock.x).toBeGreaterThanOrEqual(6);
    expect(dock.x + dock.width).toBeLessThanOrEqual(viewport.width - 6);
    expect(Math.abs(dock.x - (viewport.width - dock.x - dock.width))).toBeLessThanOrEqual(1);
    expect(viewport.height - (dock.y + dock.height)).toBeGreaterThanOrEqual(6);
    expect(viewport.height - (dock.y + dock.height)).toBeLessThanOrEqual(40);
    // The page's own bar sticks to the top, clear of the dock. A bar with a views row tucks its
    // title row above the edge (--bar-title-h) so only the views stay pinned.
    const bar = await page.locator('header.page-bar').evaluate((node) => {
      const rect = node.getBoundingClientRect();
      const views = node.querySelector(':scope > .page-bar-views');
      const grid = views !== null && getComputedStyle(node).display === 'grid';
      const tucked = grid ? Number.parseFloat(node.style.getPropertyValue('--bar-title-h')) || 0 : 0;
      const pinned = grid ? views.getBoundingClientRect().top : rect.top;
      return { top: rect.top, bottom: rect.bottom, tucked, pinned, scrolled: window.scrollY };
    });
    expect(bar.top).toBeCloseTo(-Math.min(bar.scrolled, bar.tucked), 0);
    expect(bar.pinned).toBeGreaterThanOrEqual(0);
    expect(bar.bottom).toBeLessThanOrEqual(dock.y);
    // The page's end scrolls clear of the dock.
    await page.evaluate(() => window.scrollTo({ top: document.documentElement.scrollHeight, behavior: 'instant' }));
    const end = await page
      .locator('main .app-page')
      .last()
      .evaluate((node) => node.getBoundingClientRect().bottom);
    expect(end).toBeLessThanOrEqual(dock.y + 1);
    for (const button of await nav.getByRole('button').all()) {
      if (!(await button.isVisible())) continue;
      const box = (await button.boundingBox())!;
      expect(box.width).toBeGreaterThanOrEqual(44);
      expect(box.height).toBeGreaterThanOrEqual(44);
      expect(box.y).toBeGreaterThanOrEqual(dock.y);
      expect(box.y + box.height).toBeLessThanOrEqual(dock.y + dock.height);
    }
    // Only the chosen route is marked.
    await expect(nav.locator('[aria-current="page"]')).toHaveCount(1);
    await expectNoPageOverflow(page);
  }
  // Games raises the shelf for a moment; picking a game lowers it, and the dock's
  // Games, marked as the place rather than Today, wears that game's coin.
  const games = nav.getByRole('button', { name: 'Games', exact: true });
  await expect(games).toHaveAttribute('aria-expanded', 'false');
  await games.click();
  await expect(games).toHaveAttribute('aria-expanded', 'true');
  await nav.getByRole('button', { name: /^Genshin Impact/ }).click();
  await expect(games).toHaveAttribute('aria-current', 'page');
  await expect(games).toHaveAttribute('aria-expanded', 'false');
  await expect(games.locator('[data-game-logo]')).toBeVisible();
  await expect(nav.getByRole('button', { name: 'Today', exact: true })).not.toHaveAttribute('aria-current');
  // Raised again, it marks the open game, and a tap on the page lowers it.
  await games.click();
  await expect(nav.getByRole('button', { name: /^Genshin Impact/ })).toHaveAttribute('aria-current', 'page');
  await page.locator('.focus-workspace h1').click();
  await expect(games).toHaveAttribute('aria-expanded', 'false');
});

test('? opens the keyboard shortcuts', async ({ page }) => {
  await page.keyboard.press('Shift+Slash');
  const sheet = page.getByRole('dialog', { name: 'Keyboard shortcuts' });
  await expect(sheet).toBeVisible();
  await expect(sheet.getByRole('heading', { name: 'Navigation' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(sheet).toHaveCount(0);
});
