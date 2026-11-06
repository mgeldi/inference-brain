import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// The model page, Expert view: the exact memory size (UI4). A number field under the Memory slider
// takes any positive whole number up to the most the model reads, where the page knows it; the slider
// and the field stay in step, a typed size is staged and estimated as a slider stop is, and a draft
// that is not a size is named under the field and saves nothing.

type Theme = (typeof THEMES)[number];

/** A row whose model file states a ceiling in the fixture (65,536 tokens); it is not loaded, so a save does not restart it. */
const CEILING_MODEL = 'halo-e4b';
/** The model that runs in the `ready` scenario: its file states no ceiling, and it has an estimate to follow the size. */
const OPEN_MODEL = 'aster-35b-a3b';

async function open(page: Page, query: string, key: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
}

async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const field = (page: Page, label = 'Exact size (tokens)'): Locator => page.getByRole('textbox', { name: label, exact: true });
const slider = (page: Page): Locator => page.getByRole('slider').first();
const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const rail = (page: Page): Locator => page.locator('[aria-labelledby="md-rail-title"]');

/** The figure of the cache in the estimate's legend ("Memory 4.0" next to "Model" and "Engine"), in GB. */
async function cacheGb(page: Page): Promise<number> {
  const text = await rail(page).innerText();
  const match = /Memory\s+(\d+(?:\.\d+)?)/.exec(text);
  if (match?.[1] === undefined) throw new Error(`no cache figure in the rail: ${text}`);
  return Number(match[1]);
}

/** Sends everything the page dispatches to `window.sent`, so that a test reads the action as it went out. */
async function record(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'sent', sent);
    const original = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return original(action);
    };
  });
}

function edits(page: Page): Promise<{ action: string; key?: string; fields?: Record<string, unknown> }[]> {
  return page.evaluate(() =>
    (Reflect.get(window, 'sent') as { action: string; key?: string; fields?: Record<string, unknown> }[]).filter((action) => action.action === 'edit_model'),
  );
}

test.describe('the field', () => {
  test('is in the Expert view only, a row below the Simple card, with the memory the page shows', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=simple', CEILING_MODEL);
    await expect(slider(page)).toBeVisible();
    await expect(field(page)).toHaveCount(0);
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await expect(field(page)).toHaveValue('32768');
    await expect(page.locator('#md-x-memory')).toContainText('Any whole number up to 65,536.');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '32K tokens');
    // The Simple card is where it was: the field is in the typed profile under it, not in the memory control.
    await expect(page.locator('#md-context').getByRole('textbox')).toHaveCount(0);
    const simple = await page.locator('#md-context').boundingBox();
    const row = await page.locator('#md-x-memory').boundingBox();
    expect((row?.y ?? 0) > (simple?.y ?? 0) + (simple?.height ?? 0)).toBe(true);
  });

  test('takes a size no stop has: the slider follows, the bar names it, and nothing is saved yet', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await record(page);
    await field(page).fill('40000');
    // It is taken over after a short rest (or when the field is left).
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '39K tokens');
    await expect(bar(page)).toContainText('Memory 32K → 39K');
    await expect(applyButton(page)).toBeEnabled();
    await expect(field(page)).toHaveValue('40000');
    expect(await edits(page)).toEqual([]);
  });

  test('is taken over at once when it is left, and on Enter', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await field(page).fill('20000');
    await field(page).press('Enter');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '20K tokens');
    await field(page).fill('50000');
    await field(page).blur();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '49K tokens');
    await expect(bar(page)).toContainText('Memory 32K → 49K');
  });

  test('follows the slider: a stop moves the field to its exact size', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await slider(page).focus();
    await page.keyboard.press('ArrowRight');
    await rested(page);
    await expect(field(page)).toHaveValue('65536');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await rested(page);
    await expect(field(page)).toHaveValue('16384');
    // A size typed, then a stop: the stop wins and the field says so.
    await field(page).fill('20000');
    await field(page).blur();
    await expect(field(page)).toHaveValue('20000');
    await slider(page).focus();
    await page.keyboard.press('Home');
    await expect(field(page)).toHaveValue('4096');
  });

  test('takes a size back to the saved one: no change, no pending bar', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await field(page).fill('40000');
    await field(page).blur();
    await expect(bar(page)).toContainText('Memory 32K → 39K');
    await field(page).fill('32768');
    await field(page).blur();
    await expect(bar(page)).toContainText('Nothing changed');
    await expect(applyButton(page)).toBeDisabled();
  });

  test('is saved where the row keeps its memory, and shown as the row’s memory afterwards', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await record(page);
    await field(page).fill('40000');
    await field(page).blur();
    await expect(applyButton(page)).toHaveText('Save');
    await applyButton(page).click();
    await expect(page.getByRole('region', { name: /Notifications/ }).getByRole('listitem').filter({ hasText: 'Settings saved' })).toBeVisible();
    expect(await edits(page)).toEqual([{ action: 'edit_model', key: CEILING_MODEL, fields: { context: 40_000 } }]);
    await expect(field(page)).toHaveValue('40000');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '39K tokens');
    await expect(bar(page)).toContainText('Nothing changed');
  });

  test('moves the estimate as a slider stop does', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', OPEN_MODEL);
    const before = await rail(page).innerText();
    await field(page).fill('100000');
    await field(page).blur();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '98K tokens');
    await rested(page);
    await expect.poll(() => rail(page).innerText()).not.toBe(before);
    // The cache is the part of the estimate that follows the memory: 100,000 tokens of it are more than at the lowest stop and less than at the highest.
    await expect.poll(() => cacheGb(page)).toBe(1.5);
    await slider(page).focus();
    await page.keyboard.press('Home');
    await expect(field(page)).toHaveValue('4096');
    await expect.poll(() => cacheGb(page)).toBeLessThan(1.5);
    await page.keyboard.press('End');
    await expect(field(page)).toHaveValue('262144');
    await expect.poll(() => cacheGb(page)).toBeGreaterThan(1.5);
  });
});

test.describe('a draft that is not a size', () => {
  test('is named under the field, holds the apply back and saves nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await record(page);
    const cases: readonly [string, string][] = [
      ['abc', 'Not a whole number. Digits only, for example 131072.'],
      ['1.5', 'Not a whole number.'],
      ['-5', 'Not a whole number.'],
      ['0', 'Zero is not a size. Enter 1 or more.'],
      ['65537', 'More than the model reads: 65,536 tokens at most.'],
      ['99999999999999999999', 'More than the model reads: 65,536 tokens at most.'],
    ];
    for (const [text, words] of cases) {
      await field(page).fill(text);
      await field(page).blur();
      await expect(page.locator('#md-x-memory')).toContainText(words);
      await expect(field(page)).toHaveAttribute('aria-invalid', 'true');
      await expect(bar(page)).toContainText('an entry above is not finished');
      await expect(applyButton(page)).toBeDisabled();
      // The slider stays where the memory was.
      await expect(slider(page)).toHaveAttribute('aria-valuetext', '32K tokens');
    }
    expect(await edits(page)).toEqual([]);
    // The ceiling itself is a size, and a valid size takes the refusal away.
    await field(page).fill('65536');
    await field(page).blur();
    await expect(field(page)).not.toHaveAttribute('aria-invalid', 'true');
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '64K tokens');
    await expect(applyButton(page)).toBeEnabled();
  });

  test('keeps a valid size that was typed before from being saved under an invalid draft', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await record(page);
    await field(page).fill('40000');
    await field(page).blur();
    await expect(applyButton(page)).toBeEnabled();
    await field(page).fill('4000x');
    await expect(bar(page)).toContainText('an entry above is not finished');
    await expect(applyButton(page)).toBeDisabled();
    expect(await edits(page)).toEqual([]);
    await bar(page).getByRole('button', { name: 'Discard' }).click();
    await expect(field(page)).toHaveValue('32768');
    await expect(bar(page)).toContainText('Nothing changed');
  });

  test('says nothing yet of an empty field, but does not save either', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', CEILING_MODEL);
    await field(page).fill('');
    await expect(field(page)).not.toHaveAttribute('aria-invalid', 'true');
    await expect(applyButton(page)).toBeDisabled();
    await field(page).fill('1000');
    await field(page).blur();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '1K tokens');
  });
});

test.describe('a row whose model file states no ceiling', () => {
  test('takes any size the catalog can hold, and refuses more', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en&mode=expert', OPEN_MODEL);
    await expect(page.locator('#md-x-memory')).toContainText('Any whole number.');
    await field(page).fill('300000');
    await field(page).blur();
    await expect(slider(page)).toHaveAttribute('aria-valuetext', '293K tokens');
    await field(page).fill('5000000000');
    await field(page).blur();
    await expect(page.locator('#md-x-memory')).toContainText('Too large: 4,294,967,295 tokens at most.');
    await expect(applyButton(page)).toBeDisabled();
  });
});

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the field in ${theme} and ${lang}: typed, then refused; no overflow, no serious violation, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}&mode=expert`, CEILING_MODEL, theme);
      const input = page.locator('#md-x-memory input[inputmode="numeric"]');
      await input.fill('40000');
      await input.blur();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await input.fill('70000');
      await input.blur();
      await expect(input).toHaveAttribute('aria-invalid', 'true');
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('German words for the label, the hint and the refusals', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de&mode=expert', CEILING_MODEL);
  const input = field(page, 'Genaue Größe (Tokens)');
  await expect(page.locator('#md-x-memory')).toContainText('Beliebige ganze Zahl bis 65.536.');
  await input.fill('70000');
  await input.blur();
  await expect(page.locator('#md-x-memory')).toContainText('Mehr, als das Modell liest: höchstens 65.536 Tokens.');
  await input.fill('x');
  await expect(page.locator('#md-x-memory')).toContainText('Keine ganze Zahl. Nur Ziffern, zum Beispiel 131072.');
  await input.fill('0');
  await expect(page.locator('#md-x-memory')).toContainText('Null ist keine Größe. Mindestens 1 eintragen.');
});
