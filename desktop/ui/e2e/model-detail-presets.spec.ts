import { expect, test, type Locator, type Page } from '@playwright/test';

import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

/** Where this task's review shots go: `target/agent/shots/ft2-<state>-<lang>.png`. */
const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `ft2-${name}.png`);
}

// The model page's preset **cards** (Task FT2, mockup ft2-preset-cards.html). Structure is asserted
// and screenshots go to `target/agent/shots/` at 1280 x 860, dark, in English and German, for the
// states the task names: the cards as they open (a preset chosen), one card that does not fit the
// card and is therefore locked with its reason, and the custom state where the knobs are none of
// the three.
//
// Fixture mode, headless, on the port `IB_E2E_PORT` names: no Tauri, no daemon, no model started.
// The fixture prices each preset with its own answer of `profile_costs` (`fixtureCosts.ts`).

type Theme = (typeof THEMES)[number];

const MODEL = 'aster-35b-a3b';
/** The shots this task hands in: 1280 x 860, dark, EN and DE. */
const SIZE = { width: 1280, height: 860 };

test.use({ viewport: SIZE });

// The prices of the options arrive in a debounced read behind the preview's, and the page asks again
// whenever its list of options grows. A busy machine takes its time with that; the states the test
// reads are only complete afterwards.
test.setTimeout(90_000);

async function open(page: Page, query: string, theme: Theme = 'dark', key: string = MODEL): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
}

/** A wait until the preview behind the rail has answered (the prices ride the same rest). */
async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(page.locator('#md-preset').getByRole('radiogroup')).toBeVisible();
}

const preset = (page: Page): Locator => page.locator('#md-preset');
const card = (page: Page, name: string): Locator => preset(page).getByRole('radio', { name });
const bar = (page: Page): Locator => page.locator('#md-bar');
const custom = (page: Page): Locator => preset(page).getByRole('group', { name: /Custom settings|Eigene Einstellungen/ });

/** The cards answer: their prices are in, so a fit line is a figure and not a placeholder. */
async function priced(page: Page): Promise<void> {
  await expect(preset(page).getByRole('radiogroup')).toBeVisible();
  await expect(preset(page).locator('span[class*="tabular-nums"]').first()).toBeVisible();
}

const WORDS = {
  en: { quality: 'Quality', balanced: 'Balanced', speed: 'Speed', cache16: 'Cache 16-bit', cache8: 'Cache 8-bit', ahead: 'tokens ahead', noAhead: 'no look-ahead', fits: 'Fits', nofit: 'Does not fit', upTo: 'it fits', shared: 'Also, whatever the preset', running: 'Running now', back: 'Balanced' },
  de: { quality: 'Qualität', balanced: 'Ausgewogen', speed: 'Tempo', cache16: 'Cache 16 Bit', cache8: 'Cache 8 Bit', ahead: 'Tokens voraus', noAhead: 'ohne Vorausschreiben', fits: 'Passt', nofit: 'Passt nicht', upTo: 'passt es', shared: 'Dazu, unabhängig von der Voreinstellung', running: 'Läuft jetzt', back: 'Ausgewogen' },
} as const;

for (const lang of LANGS) {
  if (lang === 'xx') continue;
  const words = WORDS[lang];

  test(`the preset cards state what each preset sets, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`, 'dark');
    await priced(page);

    // Every card names the two things its bundle really sets: the cache precision and the look-ahead.
    // (The scenario's row is set by hand, so its own card is the custom one; the three carry the
    // prices of the launches they would be.)
    await expect(card(page, words.quality)).toContainText(words.cache16);
    await expect(card(page, words.balanced)).toContainText(words.cache8);
    await expect(card(page, words.speed)).toContainText(words.cache8);
    for (const name of [words.quality, words.balanced, words.speed]) {
      const line = card(page, name);
      // The same launch drafts in all three (the file carries the head), at the depth of the bundle.
      await expect(line).toContainText(words.ahead);
      // And each carries its own fit line, priced by the library's estimate of that launch.
      await expect(line.locator('span[class*="tabular-nums"]').first()).toContainText('/');
    }
    // A preset sets no memory, no thinking and no placement: those are said once, under the cards.
    const shared = preset(page).locator('p').filter({ hasText: words.shared });
    await expect(shared).toBeVisible();
    // The shared line names the three controls a preset does not set, with the memory's own figure.
    await expect(shared).toContainText(/\d+K/);
    await expect(shared).toContainText(lang === 'en' ? 'Thinking' : 'Nachdenken');

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shot(`presets-clean-${lang}`) });
  });

  test(`a preset the card does not fit is locked, with the reason and the memory that would fit, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    // A card of 26 GB: the full-precision cache of Quality is over it (28.1 GB needed), the
    // compact caches of Balanced and Speed are not.
    await open(page, `scenario=ready&lang=${lang}&gpu=26`, 'dark');
    await priced(page);

    await expect(card(page, words.quality)).toBeDisabled();
    await expect(preset(page).getByText(words.nofit, { exact: false }).first()).toBeVisible();
    // The reason is a figure the page did not invent: GB over, and the largest memory that fits.
    await expect(preset(page).getByText(/GB/, { exact: false }).first()).toBeVisible();
    await expect(preset(page).getByText(words.upTo, { exact: false }).first()).toBeVisible();
    // The presets that do fit stay choosable.
    await expect(card(page, words.balanced)).toBeEnabled();
    await card(page, words.balanced).click();
    await rested(page);
    await expect(bar(page)).toContainText(/Preset →|Voreinstellung →/);
    expect(seen.problems).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shot(`presets-nofit-${lang}`) });
  });

  test(`the custom card states the values that are none of the three, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&mode=expert&profile=full`, 'dark');
    await priced(page);
    const chosen = preset(page).getByRole('radio', { checked: true });
    await expect(custom(page)).toBeHidden();
    await page.locator('#md-x-kv').getByRole('radio', { name: 'q4_0' }).click();
    await rested(page);
    await expect(chosen).toHaveCount(0);
    await expect(custom(page)).toBeVisible();
    // The way back is a button of the card, and the card says where the values came from.
    await expect(custom(page).getByRole('button')).toBeVisible();
    await expect(preset(page).getByText(/expert|Experten/, { exact: false }).first()).toBeVisible();
    await custom(page).getByRole('button').click();
    await rested(page);
    await expect(card(page, words.balanced)).toBeChecked();
    expect(seen.problems).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shot(`presets-custom-${lang}`) });
  });
}

test('the cards ask one price list, not one call per card', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en', 'dark');
  await priced(page);
  const asked = (await calls(page)).filter((entry) => entry.startsWith('costs'));
  expect(asked.length).toBe(1);
  expect(asked[0]).toBe(`costs ${MODEL}`);
});

test('the cards in German are the German mockup', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=de', 'dark');
  await priced(page);
  await expect(preset(page).getByRole('radiogroup', { name: 'Voreinstellung' })).toBeVisible();
  await expect(card(page, 'Qualität')).toContainText('Cache 16 Bit');
  await expect(card(page, 'Tempo')).toContainText('Tokens voraus');
  await expect(preset(page).getByText('Dazu, unabhängig von der Voreinstellung:')).toBeVisible();
  expect(seen.problems).toEqual([]);
});
