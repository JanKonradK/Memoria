import { expect, test } from '@playwright/test';
import { openGame, openSettings, gameRow } from './support';

test('Activity undoes dailies, keeps a later note and restores a deleted game', async ({ page }) => {
  await page.addInitScript(() => localStorage.setItem('memoria-onboarding', 'complete'));
  await page.goto('/');
  await page.getByRole('button', { name: 'Add a game' }).click();
  await page.getByRole('button', { name: /Genshin Impact/ }).click();
  // No server is chosen for you: pick the game's first one.
  await page.getByRole('combobox', { name: 'Server' }).click();
  await page.getByRole('option').nth(1).click();
  await page.getByRole('button', { name: 'Add Genshin', exact: true }).click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await openGame(page, 'Genshin Impact');
  await page.getByRole('button', { name: 'Tick all dailies for Genshin Impact', exact: true }).click();
  await expect(
    page.getByRole('button', { name: 'Undo completing dailies for Genshin Impact', exact: true }),
  ).toBeVisible();
  // A second independent edit must survive undo of the earlier bulk action.
  await page.evaluate(async () => {
    const path = '/src/store.ts';
    const { useApp } = await import(path);
    useApp.getState().saveNote({ gameId: useApp.getState().state.games[0].id, body: 'Keep my later note' });
  });
  await openSettings(page, 'Data & About');
  const action = page.getByRole('group', { name: 'Complete dailies: Genshin Impact', exact: true });
  await action.getByRole('button', { name: 'Undo', exact: true }).click();
  await expect(action.getByRole('button', { name: 'Undone' })).toBeDisabled();
  await page.evaluate(async () => {
    const path = '/src/store.ts';
    const { useApp, flushPersist } = await import(path);
    const state = useApp.getState().state;
    if (
      !state.notes.some(
        (note: { body: string; deleted?: boolean }) => note.body === 'Keep my later note' && !note.deleted,
      )
    )
      throw new Error('Lost later note');
    if (state.completions.some((row: { done: boolean; deleted?: boolean }) => row.done && !row.deleted))
      throw new Error('Dailies still done');
    useApp.getState().deleteGame(state.games[0].id);
    await flushPersist();
  });
  const deletion = page.getByRole('group', { name: 'Delete: Genshin Impact', exact: true });
  await deletion.getByRole('button', { name: 'Restore this item', exact: true }).click();
  await expect(deletion.getByRole('button', { name: 'Undone' })).toBeDisabled();
  await page.evaluate(async () => {
    const path = '/src/store.ts';
    const { flushPersist } = await import(path);
    await flushPersist();
  });
  await page.reload();
  await openSettings(page, 'Data & About');
  await expect(
    page.getByRole('group', { name: 'Delete: Genshin Impact', exact: true }).getByRole('button', { name: 'Undone' }),
  ).toBeDisabled();
  await page.getByRole('navigation', { name: 'Primary' }).getByRole('button', { name: 'Today', exact: true }).click();
  await expect(gameRow(page, 'Genshin Impact')).toBeVisible();
  await openGame(page, 'Genshin Impact');
  await expect(page.getByRole('button', { name: 'Tick all dailies for Genshin Impact', exact: true })).toBeVisible();
  // Notes have a tab of their own.
  await page.getByRole('tab', { name: 'Notes', exact: true }).click();
  await expect(page.getByRole('list', { name: 'Genshin Impact notes' })).toContainText('Keep my later note');
  const overflow = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
  expect(overflow).toBe(false);
});
