import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';

import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// The memory cost at every knob (Task FT2, mockup ft3-knob-costs.html): the Expert section states
// what each choice costs **in the choice** — placement as "GPU · system memory" per option, cache
// precision as GB per type, the look-ahead as the blocks of the file it loads — and the memory
// slider carries a chip of the cache its stop costs, with the largest memory the card holds under
// it. Two tones, the memory card's own thresholds: amber for a launch that is tight, red for one
// that does not fit. An option the estimate cannot price shows a dash and the reason on hover,
// never a figure it made up.
//
// Fixture mode, headless, on the port `IB_E2E_PORT` names: no Tauri, no daemon, no model started.

const MODEL = 'aster-35b-a3b';
const SIZE = { width: 1280, height: 860 };
const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

test.use({ viewport: SIZE });

// The prices of the options arrive in a debounced read behind the preview's, and the page asks again
// whenever its list of options grows. A busy machine takes its time with that; the states the test
// reads are only complete afterwards.
test.setTimeout(90_000);

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `ft2-${name}.png`);
}

const placement = (page: Page): Locator => page.locator('#md-x-placement');
const kv = (page: Page): Locator => page.locator('#md-x-kv');
const speculative = (page: Page): Locator => page.locator('#md-x-speculative');
const context = (page: Page): Locator => page.locator('#md-context');
/** The price chips of a row: the chips answer by `data-price`; a slider's tick label never does. */
const chips = (root: Locator): Locator => root.locator('[data-price]');
const tone = (root: Locator): Locator => chips(root).first();

/** The rail has answered, and with it the prices the page asked for in the read behind it. */
async function priced(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  // The row shows its options as segments where they fit and as a select where they do not; the
  // price line is part of the option in both.
  // The prices have landed: the cards' group says it is no longer busy, and the row's option
  // carries a figure. Until then the row is being filled, and is not yet a row to read.
  await expect(page.locator('#md-preset [role="radiogroup"]')).toHaveAttribute('aria-busy', 'false');
  await expect(placement(page)).toContainText(/·\s*\d+/);
}

/**
 * The options of a row, in the rendering it uses: the segments where they fit, the open select where
 * they do not. The row answers once it has a control: while the page rests, a row shows none.
 */
async function options(page: Page, root: Locator): Promise<Locator> {
  const control = root.locator('[role="radio"], [role="combobox"]').first();
  await expect(control).toBeVisible();
  const segments = root.getByRole('radio');
  if ((await segments.count()) > 0) return segments;
  // The select opens from the keyboard: the row sits low in the page, and a pointer click there
  // fights the sticky bar at the foot of it.
  await root.getByRole('combobox').first().press('Enter');
  const popup = page.getByRole('option');
  await expect(popup.first()).toBeVisible();
  return popup;
}

async function open(page: Page, query: string, key: string = MODEL): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await settled(page);
  await priced(page);
}

const WORDS = {
  en: { locked: 'not available', note: 'Under each choice: GPU', upTo: 'at most' },
  de: { locked: 'nicht verfügbar', note: 'Unter jeder Auswahl: GPU', upTo: 'höchstens' },
} as const;

for (const lang of LANGS) {
  if (lang === 'xx') continue;
  const words = WORDS[lang];

  test(`every placement and cache choice carries its cost, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&mode=expert&profile=full`);

    if (lang === 'en') {
      // Placement: "GPU · system memory" in every option the estimate can weigh, and a dash with
      // its reason for the one it cannot.
      const places = await options(page, placement(page));
      await expect(places).toHaveCount(4);
      for (const name of [/all on gpu/i, /layers/i, /moe experts/i]) {
        await expect(places.filter({ hasText: name }).first()).toContainText(/·\s*\d/);
      }
      const dash = places.filter({ hasText: /auto-?fit/i }).first();
      await expect(dash).toContainText('–');
      // The reason of the dash sits on the price line itself, for the pointer and the screen reader.
      await expect(dash.locator('span[title]').last()).toHaveAttribute('title', /.+/);
    } else {
      // The German row has no room for four segments at 1280: the page answers with a select, and
      // the price of the choice stands in the select's own line, where the choice is named.
      await expect(placement(page).getByRole('combobox')).toContainText(/·\s*([\d,]+|\u2013)/);
    }
    // The line under the segment says what the two numbers are, in words.
    await expect(placement(page).getByText(words.note)).toBeVisible();
    // The chip beside the layer stepper prices the layer count the row states.
    await expect(chips(placement(page)).last()).toContainText('·');

    // The look-ahead: the blocks of the file it loads, as a figure of its own.
    const mtp = speculative(page).getByRole('radio', { name: /mtp/i }).first();
    await expect(mtp).toBeVisible();
    await mtp.click();
    await priced(page);
    await expect(chips(speculative(page)).first()).toContainText('+');

    // Cache precision: the memory of every type, and the word for a type this build cannot take.
    const types = kv(page).getByRole('radio');
    expect(await types.count()).toBeGreaterThan(2);
    await expect(types.filter({ hasText: /GB/ }).first()).toBeVisible();
    await expect(kv(page).getByText(words.locked).first()).toBeVisible();

    // The memory slider: a chip of what its stop costs.
    await expect(chips(context(page)).first()).toContainText('GB');

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await page.screenshot({ path: shot(`costs-clean-${lang}`) });
  });

  test(`a launch the card will not take is red, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    // A 24 GB card, the launch on it as the row places it (every layer on the card), at the largest
    // memory of the ladder: over the card.
    await open(page, `scenario=ready&lang=${lang}&mode=expert&profile=full&gpu=24`);
    await context(page).getByRole('slider').focus();
    await page.keyboard.press('End');
    await priced(page);
    await expect(tone(context(page))).toHaveAttribute('data-price', 'nofit');
    await expect(tone(context(page))).toContainText('GB');
    // The stops past that limit are marked on the ladder, in the card's red.
    expect(await context(page).locator('[class*="mem-over"]').count()).toBeGreaterThan(0);
    // The line under the slider says where the ladder stops standing on the card.
    await expect(context(page).getByText(words.upTo, { exact: false }).first()).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
    await page.screenshot({ path: shot(`costs-nofit-${lang}`) });
  });

  test(`a launch that is tight is amber, and a choice with no price says so, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    // A 33 GB card, 8 GB of which other programs hold: at the largest memory of the ladder the
    // launch is over what it will have, and under the whole card — the card's amber, not its red.
    await open(page, `scenario=ready&lang=${lang}&preflight=warn&mode=expert&profile=full&gpu=33`);
    await context(page).getByRole('slider').focus();
    await page.keyboard.press('End');
    await priced(page);
    await expect(tone(context(page))).toHaveAttribute('data-price', 'tight');
    await expect(tone(context(page))).toContainText('GB');
    // An option the estimate cannot weigh carries a dash and the reason, never a figure.
    if (lang === 'en') {
      const fit = (await options(page, placement(page))).filter({ hasText: /auto-?fit/i }).first();
      await expect(fit).toContainText('–');
      await expect(fit.locator('span[title]').last()).toHaveAttribute('title', /.+/);
    }
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
    await page.screenshot({ path: shot(`costs-tight-${lang}`) });
  });
}

test('the page asks its prices in batches, never an option at a time', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&mode=expert&profile=full');
  const all = await calls(page);
  const asked = all.filter((entry) => entry.startsWith('costs'));
  // Every ask is one batch for the model, whatever the number of options in it: the page never
  // asks per card, per segment or per stop. The asks grow only when the list of options grows.
  expect(asked.length).toBeGreaterThanOrEqual(1);
  expect(new Set(asked).size).toBe(1);
  expect(asked[0]).toBe(`costs ${MODEL}`);
  expect(all.filter((entry) => entry.startsWith('preview')).length).toBeLessThanOrEqual(asked.length);
});

test('a shell that cannot price the options says so and shows no figure', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=ready&lang=en&mode=expert&profile=full&costs=off&theme=dark#/models/aster-35b-a3b');
  await ready(page);
  await expect(page.getByText('cannot price the choices', { exact: false })).toBeVisible();
  await expect(placement(page).getByRole('radio').first()).toContainText('–');
  expect(seen.problems).toEqual([]);
});
