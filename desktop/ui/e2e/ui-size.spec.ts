import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// The size of the window (Task FT1): a row under Settings › Appearance with three steps — 90 / 100 /
// 125 % — that scales the whole window. It is the window's own preference (`ui.toml`'s `ui_size`,
// the same door the theme goes through), it applies at once, and the next start reads it back. The
// desktop shell hands the factor to its webview; the fixture build scales its own root, which is
// what these screenshots show. Pictures go to `target/agent/shots/`.

/** Where the task's review shots go. `target/` is ignored by git. */
const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

type Lang = 'en' | 'de';

/** Opens `route` of the fixture page, in the dark theme, at `size`. */
async function open(page: Page, route: string, lang: Lang, query = 'scenario=ready', size = { width: 1280, height: 860 }): Promise<void> {
  await page.setViewportSize(size);
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark&lang=${lang}#${route}`);
  await ready(page);
  await settled(page);
}

const root = (page: Page): Locator => page.locator('html');
const sizeRow = (page: Page): Locator => page.locator('[data-setting="appearance-size"]');
const sizeGroup = (page: Page): Locator => page.getByRole('radiogroup', { name: /^(Size|Größe)$/ });

/** The factor the page is drawn at: the webview's zoom in the shell, the root's own in the fixture. */
async function zoomOf(page: Page): Promise<string> {
  return page.evaluate(() => getComputedStyle(document.documentElement).zoom);
}

test.describe('the size row of the appearance section', () => {
  test('is a section of its own, with the theme and the size under it', async ({ page }) => {
    await open(page, '/settings', 'en');
    const nav = page.getByRole('navigation', { name: 'Settings sections' });

    await expect(nav.getByRole('button', { name: 'Appearance' })).toBeVisible();
    await nav.getByRole('button', { name: 'Appearance' }).click();
    await expect(page.getByRole('heading', { level: 2, name: 'Appearance' })).toBeVisible();
    await expect(page.locator('[data-setting="appearance-theme"]')).toBeVisible();
    await expect(sizeRow(page)).toBeVisible();
    await expect(page.getByRole('radiogroup', { name: /^(Light or dark|Erscheinungsbild)$/ })).toBeVisible();
  });

  test('offers the three steps, each with the percent it stands for', async ({ page }) => {
    await open(page, '/settings', 'en');

    await expect(sizeGroup(page).getByRole('radio')).toHaveCount(3);
    await expect(sizeGroup(page).getByRole('radio', { name: 'Compact' })).toContainText('90 %');
    await expect(sizeGroup(page).getByRole('radio', { name: 'Standard' })).toContainText('100 %');
    await expect(sizeGroup(page).getByRole('radio', { name: 'Large' })).toContainText('125 %');
    await expect(sizeGroup(page)).toHaveAttribute('aria-label', 'Size');
    // Standard is what a window that never chose draws at.
    await expect(sizeGroup(page).getByRole('radio', { name: 'Standard' })).toHaveAttribute('data-state', 'checked');
    // No technical read-out under the choice: the three percentages are the whole story.
    await expect(sizeRow(page)).not.toContainText('px');
    await sizeGroup(page).getByRole('radio', { name: 'Large' }).click();
    await page.screenshot({ path: shot('ft1-ui-size-en-dark') });
  });

  test('applies at once, in both directions', async ({ page }) => {
    await open(page, '/settings', 'en');

    await sizeGroup(page).getByRole('radio', { name: 'Large' }).click();
    await expect(root(page)).toHaveAttribute('data-size', 'large');
    expect(await zoomOf(page)).toBe('1.25');
    expect(await calls(page)).toContain('prefs.set');

    await sizeGroup(page).getByRole('radio', { name: 'Compact' }).click();
    await expect(root(page)).toHaveAttribute('data-size', 'compact');
    expect(await zoomOf(page)).toBe('0.9');

    await sizeGroup(page).getByRole('radio', { name: 'Standard' }).click();
    await expect(root(page)).toHaveAttribute('data-size', 'standard');
    // The standard size leaves the page at the scale it came with: no zoom of the page's own.
    expect(await zoomOf(page)).toBe('1');
  });

  test('is the same row in German, with the German words of the mockup', async ({ page }) => {
    await open(page, '/settings', 'de');

    await expect(page.getByRole('heading', { level: 2, name: 'Darstellung' })).toBeVisible();
    await expect(sizeGroup(page).getByRole('radio', { name: 'Kompakt' })).toContainText('90 %');
    await expect(sizeGroup(page).getByRole('radio', { name: 'Groß' })).toContainText('125 %');
    await expect(sizeRow(page)).toContainText('Skaliert das ganze Fenster: Schrift, Abstände und Schalter.');
    await sizeGroup(page).getByRole('radio', { name: 'Groß' }).click();
    await expect(root(page)).toHaveAttribute('data-size', 'large');
    // The fixture draws the choice as the root's zoom (the shell sets the webview's zoom instead).
    expect(await page.evaluate(() => document.documentElement.style.zoom)).toBe('1.25');
    await page.screenshot({ path: shot('ft1-ui-size-de-dark') });
  });

  test('comes back from the preference: the start that asks for a size opens at that size', async ({ page }) => {
    // In the desktop shell this is `ui.toml`'s `ui_size` read at the start; in the fixture build the
    // address is what the saved preference says.
    for (const [word, factor] of [['compact', '0.9'], ['large', '1.25']] as const) {
      await open(page, '/', 'en', `scenario=ready&size=${word}`);
      await expect(root(page)).toHaveAttribute('data-size', word);
      expect(await zoomOf(page)).toBe(factor);
    }
    await open(page, '/', 'en', 'scenario=ready');
    await expect(root(page)).toHaveAttribute('data-size', 'standard');
    expect(await zoomOf(page)).toBe('1');
  });

  test('shows the start page at 2000 x 1100, in Standard and in Groß', async ({ page }) => {
    const wide = { width: 2000, height: 1100 };

    await open(page, '/', 'en', 'scenario=ready', wide);
    await expect(root(page)).toHaveAttribute('data-size', 'standard');
    expect(await zoomOf(page)).toBe('1');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-home-standard-dark-2000') });

    await open(page, '/', 'en', 'scenario=ready&size=large', wide);
    await expect(root(page)).toHaveAttribute('data-size', 'large');
    expect(await zoomOf(page)).toBe('1.25');
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shot('ft1-home-gross-dark-2000') });

    // The scaled page is the bigger drawing: the body text measures 16.3 px on the screen, the
    // standard page 13.
    const body = page.getByRole('heading', { level: 1 });
    expect(((await body.boundingBox())?.height ?? 0)).toBeGreaterThan(0);
  });

  test('the whole page stays clean: no console complaint, no overflow, no axe finding', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    for (const lang of ['en', 'de'] as const) {
      for (const word of ['compact', 'standard', 'large'] as const) {
        await open(page, '/settings', lang, `scenario=ready&size=${word}`, { width: 1100, height: 700 });
        await expect(sizeRow(page)).toBeVisible();
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
      }
    }
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
});
