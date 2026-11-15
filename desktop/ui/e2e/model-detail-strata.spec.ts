import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS } from '../src/api/fixtureOptions.ts';
import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model page of a Strata row: an engine whose memory is the adapter's option (a slider that
// moves), whose thinking is a level for the requests that name none, and whose picture reader is a
// flag of the row's arguments with a reader file beside it: a switch that works, on and off (the
// images row, `model-detail-vision.spec.ts`, has every state of it). The fixture
// switch `?engine=strata` makes the scenario's model that row with the reader and a level in its
// arguments; `?engine=strata-bare` states neither. Screenshots go to
// target/desktop-shots/model-detail-strata/ (`strata-<variant>-<lang>.png`).

const MODEL = 'aster-35b-a3b';

async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
}

async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const slider = (page: Page): Locator => page.getByRole('slider');
const bar = (page: Page): Locator => page.locator('#md-bar');
const preset = (page: Page): Locator => page.locator('#md-preset');
const vision = (page: Page): Locator => page.locator('#md-vision');
const thinking = (page: Page): Locator => page.locator('#md-thinking');
const memory = (page: Page): Locator => page.locator('#md-context');

for (const lang of LANGS) {
  test(`a Strata row with its arguments set in ${lang}: the memory it has, the reader and the level it states, no overflow, no problem`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&engine=strata&lang=${lang}`);
    // The memory is the row's 256K on a slider that moves: the engine has a memory setting.
    await expect(slider(page)).toBeEnabled();
    await expect(memory(page).locator('b').first()).toHaveText('256K');
    // The picture reader is on, because the row's arguments say so, and can be switched off here; its line names no memory figure.
    await expect(vision(page)).not.toContainText(/\d MB (of )?GPU/);
    await expect(vision(page).getByRole('switch')).toBeChecked();
    await expect(vision(page).getByRole('switch')).toBeEnabled();
    // The thinking level is the one the argument states, with its choices off.
    await expect(thinking(page).getByRole('radio', { checked: true })).toHaveCount(1);
    for (const radio of await thinking(page).getByRole('radio').all()) await expect(radio).toBeDisabled();
    // The presets bundle settings this engine does not offer that way: none is chosen.
    await expect(preset(page).getByRole('radio', { checked: true })).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    if (lang !== 'xx') await page.screenshot({ path: shotPath('model-detail-strata', 'strata', `set-${lang}`) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

for (const lang of ['en', 'de'] as const) {
  test(`a memory the engine does not offer is the row's own memory on a slider that does not move (${lang})`, async ({ page }) => {
    await open(page, `scenario=ready&engine=strata-nomemory&lang=${lang}`);
    // What the owner saw read "4K", the first stop; the row has 256K.
    await expect(memory(page).locator('b').first()).toHaveText('256K');
    await expect(memory(page).getByText('4K tokens', { exact: false })).toHaveCount(0);
    await expect(slider(page)).toHaveAttribute('aria-valuetext', /256K/);
    await expect(memory(page).getByRole('slider')).toHaveAttribute('data-disabled', '');
    await expect(memory(page)).toContainText(lang === 'en' ? 'does not offer a memory setting here' : 'bietet hier keine Gedächtnis-Einstellung an');
    await settled(page);
    await page.screenshot({ path: shotPath('model-detail-strata', 'strata', `nomemory-${lang}`) });
  });
}

test('the English words of a Strata row that states its arguments', async ({ page }) => {
  await open(page, 'scenario=ready&engine=strata&lang=en');
  await expect(memory(page)).toContainText('256K');
  // Strata's picture reader starts with the first picture and holds no GPU memory otherwise: no figure of memory is named.
  await expect(vision(page)).toContainText('Reads images in requests. The picture reader starts with the first picture and holds no GPU memory otherwise.');
  await expect(vision(page)).not.toContainText('MB of GPU memory');
  await expect(thinking(page).getByRole('radio', { name: 'Thorough', checked: true })).toBeDisabled();
  await expect(thinking(page)).toContainText('The raw argument --reasoning-effort sets thinking');
  await expect(thinking(page)).toContainText('The default for requests that name no level');
  await expect(preset(page)).toContainText('does not offer them in that form');
  await expect(page.getByText('no memory setting', { exact: false })).toHaveCount(0);
});

test('the German words of a Strata row that states its arguments', async ({ page }) => {
  await open(page, 'scenario=ready&engine=strata&lang=de');
  await expect(memory(page)).toContainText('256K');
  await expect(vision(page)).toContainText('Liest Bilder in Anfragen. Der Bildleser startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.');
  await expect(vision(page)).not.toContainText('MB GPU-Speicher');
  await expect(thinking(page).getByRole('radio', { name: 'Gründlich', checked: true })).toBeDisabled();
  await expect(thinking(page)).toContainText('Der Standard für Anfragen, die keine Stufe nennen');
  await expect(preset(page)).toContainText('bietet sie nicht in dieser Form an');
});

test('a Strata row that states neither: the reader is off and can be switched on, no level is chosen, and a level can be staged', async ({ page }) => {
  await open(page, 'scenario=ready&engine=strata-bare&lang=en');
  await expect(vision(page).getByRole('switch')).not.toBeChecked();
  await expect(vision(page).getByRole('switch')).toBeEnabled();
  await expect(vision(page)).toContainText('Off. Switching on fetches the picture reader (865.5 MB); it starts with the first picture and holds no GPU memory otherwise.');
  await expect(vision(page)).not.toContainText('that much GPU memory');
  await expect(thinking(page).getByRole('radio', { checked: true })).toHaveCount(0);
  await expect(thinking(page)).toContainText('Not set: the engine’s default');
  await thinking(page).getByRole('radio', { name: 'Short' }).click();
  await rested(page);
  await expect(bar(page)).toContainText('Thinking → Short');
  await expect(thinking(page).getByRole('radio', { name: 'Short', checked: true })).toBeVisible();
  await page.screenshot({ path: shotPath('model-detail-strata', 'strata', 'bare-staged-en') });
  await bar(page).getByRole('button', { name: 'Discard' }).click();
  await expect(thinking(page).getByRole('radio', { checked: true })).toHaveCount(0);
});

test('the memory of a Strata row moves like any other and is named in the bar', async ({ page }) => {
  await open(page, 'scenario=ready&engine=strata&lang=en');
  await slider(page).focus();
  await page.keyboard.press('ArrowLeft');
  await rested(page);
  await expect(memory(page).locator('b').first()).toHaveText('200K');
  await expect(bar(page)).toContainText('Memory 256K → 200K');
});

test('the Expert view of a Strata row opens and keeps the Simple controls above it', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&engine=strata&lang=en&mode=expert');
  await expect(page.getByRole('tab', { name: 'Expert', selected: true })).toBeVisible();
  await expect(memory(page).locator('b').first()).toHaveText('256K');
  await expect(thinking(page).getByRole('radio', { name: 'Thorough', checked: true })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  expect(seen.problems).toEqual([]);
});

for (const lang of ['en', 'de'] as const) {
  test(`a Strata row's memory lowered to 16K: its answer limit and cache window follow it and the change can be applied (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&engine=strata&lang=${lang}`);
    // Nothing follows at the row's own memory: the figures it states fit.
    await expect(memory(page)).not.toContainText(lang === 'en' ? 'follows the memory' : 'folgt dem Gedächtnis');
    await slider(page).focus();
    for (let step = 0; step < 5; step += 1) await page.keyboard.press('ArrowLeft');
    await rested(page);
    await expect(memory(page).locator('b').first()).toHaveText('16K');
    const words =
      lang === 'en'
        ? ['Answer limit 16K (follows the memory)', 'Memory kept on the GPU 16K (follows the memory)']
        : ['Antwortlimit 16K (folgt dem Gedächtnis)', 'Auf der GPU gehaltenes Gedächtnis 16K (folgt dem Gedächtnis)'];
    for (const line of words) await expect(memory(page)).toContainText(line);
    // The preview answers (no refusal of the engine in the rail) and the change can be applied.
    await expect(page.locator('[aria-labelledby="md-rail-title"]')).not.toContainText(lang === 'en' ? 'No estimate' : 'Keine Schätzung');
    await expect(bar(page).getByRole('button').last()).toBeEnabled();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('model-detail-strata', 'strata', `follows-16k-${lang}`) });
    expect(seen.problems).toEqual([]);
  });
}
