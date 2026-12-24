import { expect, test } from '@playwright/test';

// The update of the app itself: the card in the sidebar, the dialog that loads and installs, and the
// two rows in Settings.

test('nothing is said of updates while the newest version is installed', async ({ page }) => {
  await page.goto('/?scenario=ready');
  const sidebar = page.getByRole('complementary', { name: 'Sidebar' });
  await expect(sidebar.getByRole('group', { name: 'Model controls' })).toBeVisible();
  await expect(sidebar.getByRole('button', { name: 'Update' })).toHaveCount(0);
});

test('one click loads the update, checks it and closes the app', async ({ page }) => {
  await page.goto('/?scenario=ready&update=ready');
  const sidebar = page.getByRole('complementary', { name: 'Sidebar' });
  await expect(sidebar.getByText('Version 0.11.0')).toBeVisible();
  await page.screenshot({ path: 'test-results/app-update-card.png' });
  await sidebar.getByRole('button', { name: 'Update' }).click();
  const dialog = page.getByRole('dialog', { name: 'Version 0.11.0 is available' });
  await expect(dialog.getByRole('link', { name: 'What is new' })).toHaveAttribute('href', /releases\/tag\/v0\.11\.0$/);
  await dialog.getByRole('button', { name: 'Update now' }).click();
  await expect(dialog.getByRole('progressbar', { name: 'Downloading the update' })).toBeVisible();
  await page.screenshot({ path: 'test-results/app-update-dialog.png' });
  // The download is right: the app stops without another question.
  await expect(page.getByText('Force stop')).toBeVisible();
});

test('a download that goes on behind a closed dialog is installed on a second click only', async ({ page }) => {
  await page.goto('/?scenario=ready&update=ready');
  const sidebar = page.getByRole('complementary', { name: 'Sidebar' });
  await sidebar.getByRole('button', { name: 'Update' }).click();
  await page.getByRole('button', { name: 'Update now' }).click();
  await expect(page.getByRole('progressbar', { name: 'Downloading the update' })).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await page.waitForTimeout(2000);
  await expect(page.getByText('Force stop')).toHaveCount(0);
  await sidebar.getByRole('button', { name: 'Update' }).click();
  await page.getByRole('button', { name: 'Install now' }).click();
  await expect(page.getByText('Force stop')).toBeVisible();
});

test('a wrong checksum is said and nothing is installed', async ({ page }) => {
  await page.goto('/?scenario=ready&update=bad');
  await page.getByRole('complementary', { name: 'Sidebar' }).getByRole('button', { name: 'Update' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Update now' }).click();
  await expect(dialog.getByText(/did not work: release checksum mismatch/)).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Update now' })).toBeEnabled();
});

test('a copy the app cannot replace gets the way to the release page and no install button', async ({ page }) => {
  await page.goto('/?scenario=ready&update=manual');
  await page.getByRole('complementary', { name: 'Sidebar' }).getByRole('button', { name: 'Update' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('link', { name: 'Release page' })).toBeVisible();
  await expect(dialog.getByRole('button', { name: 'Update now' })).toHaveCount(0);
});

test('Settings names the version, looks on request, and switches the daily look', async ({ page }) => {
  await page.goto('/?scenario=ready#/settings');
  await expect(page.getByText('Inference Brain 0.10.0')).toBeVisible();
  await page.getByRole('button', { name: 'Check for updates' }).click();
  await expect(page.getByText('This is the newest version.')).toBeVisible();
  const daily = page.getByRole('switch', { name: 'Look for updates automatically' });
  await daily.click();
  await expect(daily).not.toBeChecked();
  await daily.scrollIntoViewIfNeeded();
  await page.screenshot({ path: 'test-results/app-update-settings.png' });
});

test('the rail shows the update as an icon with its words', async ({ page }) => {
  await page.setViewportSize({ width: 900, height: 900 });
  await page.goto('/?scenario=ready&update=ready');
  await expect(page.getByRole('button', { name: 'Version 0.11.0 is available' })).toBeVisible();
  await page.screenshot({ path: 'test-results/app-update-rail.png' });
});
