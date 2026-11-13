import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Recipes in Models ("Suitable for this PC"), in the model page (the Recipe block) and in the cards
// of the setup wizard. Structure is asserted; screenshots go to target/desktop-shots/recipes/ for the
// visual protocol (`pnpm compare recipes suggestions dark --mockup models`):
// `recipes-<scene>-<theme>-<lang>.png` at 1440 x 900, `-small` (800 x 520), `-zoom200`.
// The scenes: `suggestions` is the section of Models scrolled to its head, `block` the model page of
// Aster (a recipe that fits as written) scrolled to the block, `fork` the page of Gale Code (a recipe
// that needs a build, with the upstream switch), `wizard` step three on an empty machine.

type Theme = (typeof THEMES)[number];

const SHOT = 'recipes';
const RUN = 'recipes';

async function openAt(page: Page, route: string, query: string, theme: Theme): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#${route}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

/** The Models screen, scrolled so that the section's head is at the top of the page. */
async function openModels(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await openAt(page, '/models', query, theme);
  await expect(suggestions(page)).toBeVisible();
  await page.evaluate(() => {
    document.getElementById('models-suggestions')?.scrollIntoView({ block: 'start' });
  });
}

/** The model page of `key`, scrolled to the end of the page, where the recipe is. */
async function openDetail(page: Page, key: string, query: string, theme: Theme = 'dark'): Promise<void> {
  await openAt(page, `/models/${key}`, query, theme);
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

async function scrollToBlock(page: Page): Promise<void> {
  await page.evaluate(() => {
    const block = document.querySelector('[data-slot="recipe"]');
    block?.scrollIntoView({ block: 'center' });
  });
}

const suggestions = (page: Page): Locator => page.locator('section[aria-labelledby="models-suggestions"]');
const rows = (page: Page): Locator => page.locator('[data-slot="suggestion"]');
const row = (page: Page, name: string): Locator => rows(page).filter({ hasText: name });
const block = (page: Page): Locator => page.locator('[data-slot="recipe"]');
const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const hash = (page: Page): Promise<string> => page.evaluate(() => window.location.hash);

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

function sentActions(page: Page, kind: string): Promise<Record<string, unknown>[]> {
  return page.evaluate((wanted) => {
    const sent = Reflect.get(window, 'sent') as { action: string }[];
    return sent.filter((action) => action.action === wanted);
  }, kind);
}

const previews = async (page: Page): Promise<number> => (await calls(page)).filter((call) => call.startsWith('preview')).length;

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the suggestions in ${theme} and ${lang}: no overflow at 1440 and 800, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await openModels(page, `scenario=ready&lang=${lang}`, theme);
      await expect(rows(page)).toHaveCount(7);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.screenshot({ path: shotPath(RUN, SHOT, `suggestions-${theme}-${lang}`) });

      await page.setViewportSize({ width: 800, height: 520 });
      await page.evaluate(() => {
        document.getElementById('models-suggestions')?.scrollIntoView({ block: 'start' });
      });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath(RUN, SHOT, `suggestions-${theme}-${lang}-small`) });
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test(`the recipe block in ${theme} and ${lang}: both pages, no overflow at 1440 and 800, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      for (const [key, name] of [
        ['aster-35b-a3b', 'block'],
        ['gale-code-24b', 'fork'],
      ] as const) {
        await openDetail(page, key, `scenario=ready&lang=${lang}&mode=expert`, theme);
        await expect(block(page)).toBeVisible();
        await scrollToBlock(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath(RUN, SHOT, `${name}-${theme}-${lang}`) });

        await page.setViewportSize({ width: 800, height: 520 });
        await scrollToBlock(page);
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        await page.screenshot({ path: shotPath(RUN, SHOT, `${name}-${theme}-${lang}-small`) });
        await page.setViewportSize({ width: 1440, height: 900 });
      }
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    for (const scenario of ['empty', 'ready'] as const) {
      test(`step three of the wizard on a ${scenario} machine in ${theme} and ${lang}: provenance on the cards, no overflow, clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await openWizardModelStep(page, scenario, lang, theme);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        expect(await seriousViolations(page)).toEqual([]);
        await settled(page);
        await page.screenshot({ path: shotPath(RUN, SHOT, `wizard-${scenario}-${theme}-${lang}`) });
        await page.setViewportSize({ width: 800, height: 520 });
        await settled(page);
        expect(await overflow(page)).toBeLessThanOrEqual(0);
        await page.screenshot({ path: shotPath(RUN, SHOT, `wizard-${scenario}-${theme}-${lang}-small`) });
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
}

interface Fixture {
  productSnapshot(): Promise<{ runtimes: unknown[] }>;
  dispatch(action: unknown): Promise<string>;
}

/**
 * The model step of the wizard (the fourth). `empty` is a machine with an engine and no model (every card is a
 * suggestion that is not here); `ready` opens at the end and goes back to the model step by the
 * list of steps (every card but one is a model that is here).
 */
async function openWizardModelStep(page: Page, scenario: 'empty' | 'ready', lang: string, theme: Theme): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  if (scenario === 'ready') {
    await page.goto(`/?scenario=ready&lang=${lang}&theme=${theme}#/wizard`);
    await ready(page);
    await page.locator('nav:has([aria-current="step"]) li').nth(3).getByRole('button').click();
  } else {
    // The library has no recommendation here (`pairs=off`): an engine and no model resume at the model step.
    await page.goto(`/?scenario=empty&lang=${lang}&theme=${theme}&pairs=off#/models`);
    await ready(page);
    await page.evaluate(() =>
      (Reflect.get(window, 'ibFixture') as Fixture).dispatch({
        action: 'adopt_runtime',
        registration: { id: 'llama-cpp-b1', backend: 'llama-cpp', label: 'llama.cpp', version: 'b1', program: '/usr/bin/llama-server', runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
      }),
    );
    await expect.poll(async () => (await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot())).runtimes.length).toBe(1);
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
  }
  await expect(page.locator('[data-slot="recipe-provenance"]').first()).toBeVisible();
}

test('a 720 x 450 window at 200 % zoom does not overflow, on the suggestions and on the block', async ({ browser, baseURL }) => {
  const context = await browser.newContext({ viewport: { width: 720, height: 450 }, deviceScaleFactor: 2, baseURL });
  const page = await context.newPage();
  await openModels(page, 'scenario=ready&lang=en');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath(RUN, SHOT, 'suggestions-dark-en-zoom200') });
  await openDetail(page, 'gale-code-24b', 'scenario=ready&lang=en&mode=expert');
  await scrollToBlock(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath(RUN, SHOT, 'fork-dark-en-zoom200') });
  await context.close();
});

test('the block in the Simple view: below the four settings, in both themes and languages', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  for (const [theme, lang] of [
    ['dark', 'en'],
    ['light', 'de'],
  ] as const) {
    await openDetail(page, 'aster-35b-a3b', `scenario=ready&lang=${lang}&mode=simple`, theme);
    await expect(block(page)).toBeVisible();
    await expect(page.locator('#md-expert-head')).toHaveCount(0);
    await scrollToBlock(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath(RUN, SHOT, `simple-${theme}-${lang}`) });
  }
  expect(seen.problems).toEqual([]);
});

test.describe('the suggestions of Models', () => {
  test('the rows are the recipes, what is not on this PC first, each with its fit', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    const names = await rows(page).locator('[data-slot="suggestion-name"]').allTextContents();
    expect(names).toEqual([
      'Cedar 14B',
      'Fjord 120B',
      'Gale Code 24B',
      'Aster 35B-A3B',
      'Borealis 27B',
      'Halo E4B',
      'Dune Scout 17B-16E',
    ]);
    await expect(row(page, 'Cedar 14B')).toContainText('Fits as measured');
    await expect(row(page, 'Borealis 27B')).toContainText('Fits with 64K of memory');
    await expect(row(page, 'Dune Scout 17B-16E')).toContainText('Also uses system memory');
    await expect(row(page, 'Fjord 120B')).toContainText('Needs the turboquant build');
    // The size is what the recipe states; the row of a model that is here says what is on disk.
    await expect(row(page, 'Cedar 14B')).toContainText('9.8 GB');
    await expect(row(page, 'Aster 35B-A3B')).toContainText('21.4 GB');
  });

  test('provenance_is_always_visible_next_to_recipe_values', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    const all = rows(page);
    await expect(all).toHaveCount(7);
    for (let index = 0; index < 7; index += 1) {
      const one = all.nth(index);
      const line = one.locator('[data-slot="recipe-provenance"]');
      await expect(line).toBeVisible();
      // What the values are, when, on what, with which engine and revision.
      await expect(line).toContainText(/Measured, not guaranteed|An example, not measured/);
      await expect(line).toContainText('2026-10-12');
      await expect(line).toContainText(/graphics card and \d+\sGB of system memory/);
      await expect(line).toContainText('llama.cpp b6871');
    }
    await expect(row(page, 'Halo E4B').locator('[data-slot="recipe-provenance"]')).toContainText('An example, not measured');
    // The method is the line's tooltip, and no row calls its values a guarantee.
    await expect(row(page, 'Aster 35B-A3B').locator('[data-slot="recipe-provenance"]')).toHaveAttribute('title', /Method: A fixed prompt/);
    await expect(page.getByText(/guaranteed/i).filter({ hasNotText: /not guaranteed/ })).toHaveCount(0);
  });

  test('a_recipe_for_a_larger_card_is_auto_fitted_and_says_so (the row)', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    const borealis = row(page, 'Borealis 27B');
    const adjusted = borealis.locator('[data-slot="recipe-adjusted"]');
    await expect(adjusted).toContainText('Adjusted to this PC.');
    await expect(adjusted).toContainText('Measured on a 48 GB card; this PC has a 32 GB card.');
    await expect(adjusted).toContainText('memory 128K → 64K');
    // A recipe measured on this card says nothing of the kind.
    await expect(row(page, 'Aster 35B-A3B').locator('[data-slot="recipe-adjusted"]')).toHaveCount(0);
  });

  test('a_fork_only_recipe_offers_the_fallback (the row)', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    for (const name of ['Fjord 120B', 'Gale Code 24B']) {
      const one = row(page, name);
      await expect(one).toContainText('Needs the turboquant build');
      await expect(one.locator('[data-slot="recipe-needs"]')).toContainText('Upstream fallback available');
    }
  });

  test('Download opens Add model on the Hugging Face tab, looking for that repository; Open goes to the model page', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    await row(page, 'Cedar 14B').getByRole('button', { name: 'Download Cedar 14B' }).click();
    const sheet = page.getByRole('dialog', { name: 'Add a model' });
    await expect(sheet).toBeVisible();
    await expect(sheet.getByRole('tab', { name: 'Hugging Face' })).toHaveAttribute('aria-selected', 'true');
    await expect(sheet.getByRole('searchbox').or(sheet.getByRole('textbox')).first()).toHaveValue('acme-labs/Cedar-14B-GGUF');
    await page.keyboard.press('Escape');
    await expect(sheet).toBeHidden();

    await row(page, 'Aster 35B-A3B').getByRole('button', { name: 'Open Aster 35B-A3B and its recipe' }).first().click();
    expect(await hash(page)).toBe('#/models/aster-35b-a3b');
  });

  test('Search all models opens Add model on the Hugging Face tab with nothing searched', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=en');
    await suggestions(page).getByRole('button', { name: 'Search all models' }).click();
    const sheet = page.getByRole('dialog', { name: 'Add a model' });
    await expect(sheet.getByRole('tab', { name: 'Hugging Face' })).toHaveAttribute('aria-selected', 'true');
  });

  test('without the recipes slice the section shows the recommendation, and the rest of the page is whole', async ({ page }) => {
    // No recipe can be read: the library's pairs for this PC are the suggestions (the installed app,
    // whose shipped recipes are examples, said "No tested suggestions" there).
    await openAt(page, '/models', 'scenario=ready&lang=en&setup=off', 'dark');
    await expect(suggestions(page).getByRole('table', { name: 'Recommended for this PC' })).toBeVisible();
    await expect(suggestions(page)).not.toContainText('This version cannot read the tested suggestions yet.');
    await expect(rows(page)).toHaveCount(0);
    await expect(page.getByRole('main').getByRole('list').getByRole('listitem')).toHaveCount(9);
  });

  test('the German page says it in German, the summary too where the data has one', async ({ page }) => {
    await openModels(page, 'scenario=ready&lang=de');
    await expect(suggestions(page)).toContainText('Getestete Vorschläge');
    await expect(row(page, 'Cedar 14B')).toContainText('Klein und schnell.');
    await expect(row(page, 'Cedar 14B').locator('[data-slot="recipe-provenance"]')).toContainText('Gemessen, nicht garantiert');
    await expect(row(page, 'Borealis 27B').locator('[data-slot="recipe-adjusted"]')).toContainText('An diesen PC angepasst.');
    await expect(row(page, 'Fjord 120B').locator('[data-slot="recipe-needs"]')).toContainText('Upstream-Ersatz vorhanden');
  });
});

test.describe('the recipe block of the model page', () => {
  test('a model with a recipe shows it in both views, with the measurement beside the values', async ({ page }) => {
    for (const mode of ['simple', 'expert']) {
      await openDetail(page, 'aster-35b-a3b', `scenario=ready&lang=en&mode=${mode}`);
      const one = block(page);
      await expect(one).toBeVisible();
      await expect(one.getByRole('heading', { name: 'Recipe' })).toBeVisible();
      await expect(one.locator('[data-slot="recipe-provenance"]')).toContainText('Measured, not guaranteed');
      await expect(one.locator('[data-slot="recipe-provenance"]')).toContainText('2026-10-12 · one 32 GB graphics card and 64 GB of system memory · llama.cpp b6871');
      // The values and the measurement are in the one card.
      await expect(one.getByRole('table')).toContainText('128K');
      await expect(one.getByRole('table')).toContainText('All on the GPU');
    }
  });

  test('a model no recipe is about has no block, and takes no room for one', async ({ page }) => {
    await openDetail(page, 'ember-flash', 'scenario=ready&lang=en&mode=expert');
    await expect(block(page)).toHaveCount(0);
    await expect(page.locator('#md-provenance')).toBeHidden();
  });

  test('without the recipes slice the page has no block', async ({ page }) => {
    await openDetail(page, 'aster-35b-a3b', 'scenario=ready&lang=en&setup=off');
    await expect(block(page)).toHaveCount(0);
  });

  test('a_recipe_for_a_larger_card_is_auto_fitted_and_says_so', async ({ page }) => {
    // Borealis was measured on a 48 GB card and runs here on FreeToken: the recipe says so and is not applied.
    await openDetail(page, 'borealis-27b', 'scenario=ready&lang=en&mode=expert');
    const one = block(page);
    await expect(one.locator('[data-slot="recipe-adjusted"]')).toContainText('Adjusted to this PC. Measured on a 48 GB card; this PC has a 32 GB card.');
    await expect(one).toContainText('memory 128K → 64K');
    await expect(one).toContainText('Measured on llama.cpp b6871; this model runs on FreeToken.');
    await expect(one.getByRole('button', { name: 'Use these settings' })).toHaveCount(0);

    // A model on the engine of the recipe: the lowered value is the one that is staged, and the page says why it differs.
    await openDetail(page, 'dune-scout-17b', 'scenario=ready&lang=en&mode=expert');
    const dune = block(page);
    await expect(dune.locator('[data-slot="recipe-adjusted"]')).toContainText('Adjusted to this PC.');
    await expect(dune.locator('[data-slot="recipe-adjusted"]')).toContainText('part of the model in system memory');
    await expect(dune.locator('[data-setting="gpu_layers"]')).toContainText('Fitted automatically');
    await expect(dune.locator('[data-setting="gpu_layers"]')).toContainText('Lowered from All on the GPU for this PC');
  });

  test('a_fork_only_recipe_offers_the_fallback', async ({ page }) => {
    await openDetail(page, 'gale-code-24b', 'scenario=ready&lang=en&mode=expert');
    const one = block(page);
    await expect(one).toContainText('Needs the turboquant build.');
    await expect(one).toContainText('The cache precision turbo3 exists only in the turboquant build.');
    const upstream = one.getByRole('switch', { name: 'Use the upstream values instead' });
    // The standard build is the safe default: the switch is on and the values are the upstream ones.
    await expect(upstream).toBeChecked();
    await expect(one.locator('[data-setting="kv_cache"]')).toContainText('q4_0');
    await expect(one.locator('[data-setting="kv_cache"]')).toContainText('Upstream value; measured: turbo3');
    await expect(one.locator('[data-setting="context"]')).toContainText('64K');
    await expect(one).toContainText('Memory-cache precision: q4_0 instead of turbo3.');

    // The values as measured need the build: the engine says so, and nothing of them is staged.
    await upstream.click();
    await expect(one.locator('[data-setting="kv_cache"]')).toContainText('turbo3');
    await expect(one.locator('[data-setting="kv_cache"]')).toContainText('Needs the turboquant build');
    await expect(one.locator('[data-setting="context"]')).toContainText('96K');
  });

  test('applying_a_recipe_goes_through_the_preview_and_the_diff', async ({ page }) => {
    await openDetail(page, 'aster-35b-a3b', 'scenario=resident&lang=en&mode=expert');
    await record(page);
    const looked = await previews(page);
    await expect(applyButton(page)).toBeDisabled();
    await expect(bar(page)).toContainText('Running with these settings');

    await block(page).getByRole('button', { name: 'Use these settings' }).click();
    // Staged, nothing saved: the page asked the library for the preview of the edits, and the bar says what saving does.
    await expect(bar(page)).toContainText('Memory 256K → 128K');
    await expect(applyButton(page)).toBeEnabled();
    await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
    expect(await previews(page)).toBeGreaterThan(looked);
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await expect(block(page).getByRole('status')).toContainText('settings are staged');
    await expect(block(page).getByRole('button', { name: 'Staged' })).toBeDisabled();

    // Discard takes it all back; nothing was written.
    await bar(page).getByRole('button', { name: 'Discard' }).click();
    await expect(bar(page)).toContainText('Running with these settings');
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await expect(block(page).getByRole('button', { name: 'Use these settings' })).toBeEnabled();

    // Applying is the page's own apply: one edit with the typed settings, then the restart.
    await block(page).getByRole('button', { name: 'Use these settings' }).click();
    await expect(applyButton(page)).toBeEnabled();
    await applyButton(page).click();
    // The row carries raw arguments that state the same settings: the page shows the one-time change first.
    const dialog = page.getByRole('dialog', { name: 'The arguments of this model change once' });
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('-ngl 99');
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await dialog.getByRole('button', { name: 'Apply and restart' }).click();
    await expect.poll(async () => (await sentActions(page, 'edit_model')).length).toBe(1);
    const [edit] = await sentActions(page, 'edit_model');
    expect(edit).toMatchObject({ action: 'edit_model', key: 'aster-35b-a3b' });
    expect(JSON.stringify(edit)).toContain('131072');
  });

  test('applying a recipe that replaces a raw argument shows the one-time change of the arguments before it saves', async ({ page }) => {
    await openDetail(page, 'gale-code-24b', 'scenario=ready&lang=en&mode=expert');
    await record(page);
    await block(page).getByRole('button', { name: 'Use these settings' }).click();
    await expect(applyButton(page)).toBeEnabled();
    await applyButton(page).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText('-ctk q8_0');
    // Nothing is written until the person confirms.
    expect(await sentActions(page, 'edit_model')).toEqual([]);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    expect(await sentActions(page, 'edit_model')).toEqual([]);
  });

  test('a setting that has no typed place is listed with the way to set it, and is not staged', async ({ page }) => {
    await openDetail(page, 'aster-35b-a3b', 'scenario=ready&lang=en&mode=expert');
    for (const key of ['batch', 'threads']) {
      await expect(block(page).locator(`[data-setting="${key}"]`)).toContainText('No setting of the model page; use the raw arguments');
    }
    await block(page).getByRole('button', { name: 'Use these settings' }).click();
    // Four settings change the page: the memory, the placement, the slots and the cache precision.
    await expect(block(page).getByRole('status')).toContainText('4 settings are staged');
  });

  test('the German block says it in German', async ({ page }) => {
    await openDetail(page, 'gale-code-24b', 'scenario=ready&lang=de&mode=expert');
    const one = block(page);
    await expect(one.getByRole('heading', { name: 'Rezept' })).toBeVisible();
    await expect(one.locator('[data-slot="recipe-provenance"]')).toContainText('Gemessen, nicht garantiert');
    await expect(one.getByRole('switch', { name: 'Stattdessen die Upstream-Werte verwenden' })).toBeChecked();
    await expect(one.getByRole('button', { name: 'Diese Einstellungen verwenden' })).toBeVisible();
  });
});

test.describe('the cards of the wizard', () => {
  test('every card that is a recipe says where its values come from; one that was adjusted or needs a build says so', async ({ page }) => {
    await openWizardModelStep(page, 'empty', 'en', 'dark');
    const lines = page.locator('[data-slot="recipe-provenance"]');
    await expect(lines).toHaveCount(6);
    for (let index = 0; index < 6; index += 1) await expect(lines.nth(index)).toContainText('2026-10-12');
    await expect(page.locator('[data-slot="recipe-adjusted"]').filter({ hasText: 'memory 128K → 64K' })).toHaveCount(1);
    await expect(page.locator('[data-slot="recipe-needs"]').filter({ hasText: 'Upstream fallback available' })).not.toHaveCount(0);
  });
});
