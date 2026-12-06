import { expect, test } from '@playwright/test';
import { openSettings, calendarAxe, readStoredState, showTimeline } from './support';
import { emptyState } from '@memoria/shared';
import { makeEvent, makeGame } from '../../shared/test/helpers';
import { eventFingerprint, planSeedImport } from '../src/data/seed-events';

test('Genshin timeline separates worlds and refreshes legacy facts with confirmed calendar dates', async ({
  page,
}, info) => {
  const now = Date.parse('2026-11-18T12:00:00Z');
  await page.clock.setFixedTime(new Date(now));
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  const game = makeGame({
    name: 'Genshin Impact',
    presetKey: 'genshin',
    accountLabel: 'Technoplane!!',
    updatedAt: now,
  });
  const state = { ...emptyState(), games: [game] };
  state.events = planSeedImport(state, now)
    .filter((plan) => plan.kind === 'add')
    .map((plan, index) => {
      const event = makeEvent({
        id: `seed-${index}`,
        gameId: game.id,
        name: plan.seed!.name,
        type: plan.seed!.type,
        category: plan.seed!.category,
        bannerKind: plan.seed!.bannerKind,
        start: plan.start!,
        end: plan.end!,
        dailyTouch: plan.seed!.dailyTouch ?? false,
        notify: plan.seed!.notify ?? true,
        notes: plan.seed!.notes ?? '',
        sourceKey: plan.seed!.sourceKey,
        seedHash: plan.hash,
        updatedAt: now,
        // Deliberately interleave old manual positions. Sections must still take precedence.
        sort: -index,
      });
      if (event.sourceKey === 'genshin:21971') {
        event.name = 'Where Kristall Roots Run Deep — time TBC';
        event.end -= 86_400_000;
        event.seedHash = eventFingerprint(event);
        delete event.category;
      }
      return event;
    });
  await page.goto('/');
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await page.getByRole('button', { name: 'Settings', exact: true }).click();
  await openSettings(page, 'Data');
  await page.locator('input[type="file"]').setInputFiles({
    name: 'genshin-legacy.json',
    mimeType: 'application/json',
    buffer: Buffer.from(JSON.stringify(state)),
  });
  await page.getByRole('button', { name: 'Merge backup', exact: true }).click();
  await expect(page.getByText('Backup merged.')).toBeVisible();
  // Loading the stored document is when the app safely refreshes bundled facts.
  // Saving is debounced, so wait for the merged events to be stored before reopening.
  await expect.poll(async () => (await readStoredState(page))?.events?.length ?? 0).toBeGreaterThan(0);
  await page.reload();
  await page.getByRole('button', { name: 'Calendar', exact: true }).click();
  const view = page.getByRole('radiogroup', { name: 'Event view' });
  await showTimeline(page);
  const groups = page.locator('[data-timeline-event-group]');
  await expect
    .poll(() => groups.evaluateAll((nodes) => nodes.map((node) => node.getAttribute('data-timeline-event-group'))))
    .toEqual(['teyvat', 'miliastra', 'banners']);
  const teyvat = page.locator('[data-timeline-event-group="teyvat"]');
  const mw = page.locator('[data-timeline-event-group="miliastra"]');
  const banners = page.locator('[data-timeline-event-group="banners"]');
  await expect(
    teyvat.getByRole('button', { name: /Open Genshin Impact event: Imaginarium Theater/ }).first(),
  ).toHaveCount(1);
  await expect(
    teyvat.getByRole('button', { name: /Open Genshin Impact event: Stygian Onslaught/ }).first(),
  ).toHaveCount(1);
  await expect(mw.locator('[data-event-tag]')).not.toHaveCount(0);
  await expect(
    banners.getByRole('button', { name: /Open Genshin Impact event: Wonderland Treasures/ }).first(),
  ).toHaveCount(1);
  // Upcoming events count down on desktop; stale TBC facts refresh against the bundled feed on reload.
  const frames = state.events.find((event) => event.sourceKey === 'seed:genshin:7.2-frames')!;
  if (page.viewportSize()!.width >= 1024) {
    await expect(page.locator(`[data-event-id="${frames.id}"] [data-event-countdown]`)).toHaveText(/in \d+d$/);
  }
  const refreshed = state.events.find((event) => event.sourceKey === 'genshin:21971')!;
  const refreshedOpen = page.locator(`[data-event-id="${refreshed.id}"] button[aria-label^="Open "]`);
  await expect(refreshedOpen).not.toHaveAttribute('aria-label', /TBC/);
  await expect(refreshedOpen).toHaveAttribute('aria-description', /26 Jan 2027/);
  for (const theme of ['dark', 'light']) {
    if (theme === 'light') await page.emulateMedia({ colorScheme: 'light' });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all(
        document
          .getAnimations()
          .filter((animation) => Number.isFinite(animation.effect?.getComputedTiming().endTime))
          .map((animation) => animation.finished.catch(() => {})),
      );
    });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    expect(await calendarAxe(page)).toEqual([]);
    await teyvat.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath(`genshin-timeline-${theme}.png`) });
    await banners.scrollIntoViewIfNeeded();
    await page.screenshot({ path: info.outputPath(`genshin-timeline-banners-${theme}.png`) });
  }
  await view.getByRole('radio', { name: 'Month', exact: true }).click();
  const panel = page.locator('.cal-panel');
  await expect(panel).toBeVisible();
  // A timed event is listed on the day it starts, at its clock time, in Month view's Starts list.
  await page.getByRole('button', { name: /^Friday 27 November/ }).click();
  await expect(panel.getByRole('heading', { name: /^Starts \d+/ })).toBeVisible();
  for (const fold of await panel.getByRole('button', { name: /^Show all / }).all()) await fold.click();
  await expect(panel).toContainText(frames.name);
  await expect(panel.locator('.cal-panel-time').first()).toHaveText(/\d\d:\d\d/);
});
