import { copyFileSync, mkdirSync } from 'node:fs';
import { basename, resolve } from 'node:path';

import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Edge0 reads images: what a person sees of it, in both languages at 1280 x 800 and at 700 px wide, with nothing
// clipped or wrapped where it should not be. The model page (images on, off, off with the reader file to fetch, and
// the install that predates the reader program, which refuses), the wizard's pair card and the Hugging Face folder
// result and page. Screenshots go to target/desktop-shots/edge0-vision/<screen>-<state>-<lang>-<width>.png, and to
// the folder IB_EXTRA_SHOTS names, when it is set.

const MODEL = 'aster-35b-a3b';
const LANGS = ['en', 'de'] as const;
type Lang = (typeof LANGS)[number];
const SIZES = [
  { name: '1280', width: 1280, height: 800 },
  { name: '700', width: 700, height: 900 },
] as const;

async function shoot(page: Page, screen: string, state: string, lang: Lang, size: string): Promise<void> {
  await settled(page);
  const path = shotPath('edge0-vision', screen, `${state}-${lang}-${size}`);
  await page.screenshot({ path });
  const extra = process.env.IB_EXTRA_SHOTS;
  if (extra !== undefined && extra !== '') {
    mkdirSync(resolve(extra), { recursive: true });
    copyFileSync(path, resolve(extra, basename(path)));
  }
}

/** No element inside `root` reaches past its right edge, and none that clips its text cuts any (an ellipsis is a cut). */
async function nothingClipped(root: Locator): Promise<void> {
  const clipped = await root.evaluate((element) => {
    const right = element.getBoundingClientRect().right;
    return [...element.querySelectorAll('*')]
      .filter((node) => node.closest('.sr-only') === null)
      .filter((node) => node.getBoundingClientRect().right > right + 1 || (node.scrollWidth > node.clientWidth + 1 && getComputedStyle(node).overflowX !== 'visible'))
      .map((node) => `${node.tagName} ${node.textContent.slice(0, 40)}`);
  });
  expect(clipped).toEqual([]);
}

// --- the model page -----------------------------------------------------------------------------------------

const vision = (page: Page): Locator => page.locator('#md-vision');
const bar = (page: Page): Locator => page.locator('#md-bar');
const switchOf = (page: Page): Locator => vision(page).getByRole('switch');

interface PageState {
  readonly name: string;
  readonly query: string;
  /** The switch is turned and saved: the refusal of an install without the reader program is on the bar. */
  readonly refused?: boolean;
  readonly on: boolean;
}

const STATES: readonly PageState[] = [
  { name: 'on', query: 'vision=on-processor', on: true },
  { name: 'off', query: 'vision=off-processor', on: false },
  { name: 'off-fetch', query: 'vision=fetch-processor', on: false },
  { name: 'engine-too-old', query: 'vision=old-processor', on: true, refused: true },
];

for (const lang of LANGS) {
  for (const size of SIZES) {
    for (const state of STATES) {
      test(`the Edge0 model page, images ${state.name}, ${lang} at ${size.name}: nothing clipped, nothing wrapped out of place`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await page.setViewportSize({ width: size.width, height: size.height });
        await page.emulateMedia({ colorScheme: 'dark' });
        await page.goto(`/?scenario=ready&lang=${lang}&theme=dark&engine=edge0&${state.query}#/models/${MODEL}`);
        await ready(page);
        await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
        await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
        if (state.refused === true) {
          await switchOf(page).click();
          await expect(bar(page).getByRole('button', { name: lang === 'en' ? 'Save' : 'Speichern' })).toBeEnabled();
          await bar(page).getByRole('button', { name: lang === 'en' ? 'Save' : 'Speichern' }).click();
          await expect(bar(page).getByRole('alert')).toBeVisible();
          await expect(bar(page)).toContainText(lang === 'en' ? 'Reinstall Edge0 under Engines' : 'Edge0 unter Engines neu installieren');
        }
        if (state.on) await expect(switchOf(page)).toBeChecked();
        else await expect(switchOf(page)).not.toBeChecked();
        await vision(page).scrollIntoViewIfNeeded();
        await expect(vision(page)).toBeVisible();
        await nothingClipped(vision(page));
        await nothingClipped(bar(page));
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await shoot(page, 'model-page', state.name, lang, size.name);
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
}

// --- the wizard's pair card ---------------------------------------------------------------------------------

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();

function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

for (const lang of LANGS) {
  for (const size of SIZES) {
    test(`the wizard's Edge0 pair card, ${lang} at ${size.name}: the Images row and the tag, nothing clipped`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize({ width: size.width, height: size.height });
      await page.emulateMedia({ colorScheme: 'dark' });
      await page.goto(`/?scenario=empty&lang=${lang}&theme=dark&pairs=edge0#/wizard`);
      await ready(page);
      await expect.poll(() => stepNumber(page)).toBeGreaterThan(0);
      if ((await stepNumber(page)) === 1) await primary(page).click();
      await expect.poll(() => stepNumber(page)).toBe(2);
      const row = page.locator('[data-fact="images"]');
      await expect(row).toHaveCount(1);
      await expect(row).toContainText(lang === 'en' ? 'Reads images (Vision) · picture reader 865.5 MB, in the download' : 'Liest Bilder (Vision) · Bildleser 865,5 MB, im Download');
      await expect(page.locator('[data-tag="images"]').first()).toBeVisible();
      await row.scrollIntoViewIfNeeded();
      await shoot(page, 'wizard', 'pair-card', lang, size.name);
      // The row itself is `display: contents`: the list of cards it stands in is what is checked.
      await nothingClipped(page.getByRole('radiogroup').first());
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

// --- the Hugging Face folder ---------------------------------------------------------------------------------

const Q3K = 'Edge0-145B-q3k';

for (const lang of LANGS) {
  for (const size of SIZES) {
    test(`the Hugging Face tab's Edge0 folder, ${lang} at ${size.name}: the Images tag on the result and on the open folder`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize({ width: size.width, height: size.height });
      await page.emulateMedia({ colorScheme: 'dark' });
      await page.goto(`/?scenario=ready&lang=${lang}&theme=dark&hf=fast#/models`);
      await ready(page);
      await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
      const panel = page.getByRole('dialog');
      await expect(panel).toBeVisible();
      await panel.getByRole('tab').last().click();
      await panel.getByRole('searchbox').fill('edge0');
      await panel.getByRole('searchbox').press('Enter');
      const list = panel.getByRole('region', { name: lang === 'en' ? 'Search results' : 'Suchergebnisse' });
      await expect(list).toBeVisible();
      const images = lang === 'en' ? 'Images' : 'Bilder';
      const row = list.getByRole('listitem').filter({ has: page.getByRole('button', { name: Q3K, exact: true }) });
      await expect(row.getByText(images, { exact: true })).toHaveCount(1);
      await row.scrollIntoViewIfNeeded();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await shoot(page, 'huggingface', 'folder-result', lang, size.name);
      await list.getByRole('button', { name: Q3K, exact: true }).click();
      await expect(panel.getByRole('heading', { level: 3, name: Q3K })).toBeVisible();
      await expect(panel.getByText(images, { exact: true })).toHaveCount(1);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await shoot(page, 'huggingface', 'folder-page', lang, size.name);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}
