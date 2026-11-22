import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { EngineRankingSchema } from '../src/api/ranking.ts';
import rankingWire from '../src/api/wire/ranking.json' with { type: 'json' };
import { calls, chooseManually, overflow, push, ready, sayAdopt, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// R2-1: the engine step of the wizard lists every engine of the product, in the order the library
// worked out for this PC, with the reasons behind each place and the way each one gets onto the PC;
// the primary button follows the route of the chosen card. The recommendation is the library's
// (`engine_ranking` of the product snapshot); the fixture carries what the Rust types wrote for the
// fixture machine (an NVIDIA card with 32 GiB and 92 GiB of system memory, on Linux and on Windows).
// Cards are found by their value (the backend kind), which no language changes.
//   engine-step-<lang>-<size>.png in target/desktop-shots/r2c/: the step as a person meets it.

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const card = (page: Page, backend: string): Locator => page.locator(`[role="radio"][value="${backend}"]`);
const BACKENDS = ['strata', 'polystrata', 'edge0', 'basalt', 'ninfer', 'llama-cpp', 'vllm', 'freetoken'];

async function openEngineStep(page: Page, query: string, theme: (typeof THEMES)[number] = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/wizard`);
  await ready(page);
  // The window opens on the recommendation, which "Choose manually" passes: the engine step is the third.
  await chooseManually(page);
  await expect(page.getByRole('radio').first()).toBeVisible();
}

interface Fixture {
  productSnapshot(): Promise<Record<string, unknown>>;
}

/** The product service says another ranking, as it would for another machine or after a new measurement. */
async function sayRanking(page: Page, name: keyof typeof rankingWire): Promise<void> {
  const snapshot = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot());
  await push(page, { kind: 'product', snapshot: { ...snapshot, engine_ranking: EngineRankingSchema.parse(rankingWire[name]) } });
}

/** The values of the fields of the open dialog. */
function dialogValues(page: Page): Promise<string[]> {
  return page.getByRole('dialog').locator('input').evaluateAll((inputs) => inputs.map((input) => (input as HTMLInputElement).value));
}

async function order(page: Page): Promise<(string | null)[]> {
  return page.getByRole('radio').evaluateAll((radios) => radios.map((radio) => radio.getAttribute('value')));
}

test.describe('every engine is a card, in the library order', () => {
  test('all eight are listed, the first one that can be used is recommended and chosen, and each says why', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await openEngineStep(page, 'scenario=empty&lang=en');
    expect(await order(page)).toEqual(BACKENDS);
    // "Choose manually" starts on the engine of the pair that was shown (Strata here), not on the ranking's first.
    await expect(card(page, 'strata')).toBeChecked();
    await expect(card(page, 'strata').getByText('Recommended', { exact: true })).toHaveCount(1);
    await expect(page.getByText('Recommended', { exact: true })).toHaveCount(1);
    // The reasons are short words, and the old promise of "later, under Engines" is gone.
    await expect(page.locator('[data-why]')).toHaveCount(8);
    await expect(page.locator('[data-why="strata"]')).toContainText('Built for large mixture-of-experts (MoE) models');
    // What to know is kept apart from why: a caveat is not a reason to choose an engine.
    await expect(page.locator('[data-why="strata"]')).not.toContainText('prepared');
    await expect(page.locator('[data-note="strata"]')).toContainText('Needs a prepared model');
    await expect(page.locator('[data-note="vllm"]')).toContainText('Needs models in its own format');
    await expect(page.locator('[data-note="llama-cpp"]')).toHaveCount(0);
    await expect(page.locator('[data-why]').getByText('Uses the graphics card')).toHaveCount(0);
    await expect(page.locator('[data-why="llama-cpp"]')).toContainText('Reads almost every model');
    await expect(page.getByText(/once the first model runs/)).toHaveCount(0);
    await expect(page.getByText(/^More engines/)).toHaveCount(0);
    // What the order rests on is said once.
    await expect(page.getByText(/No measurement compares the engines on hardware like this/)).toBeVisible();
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('each card says how the engine gets onto the PC', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    // A Linux PC installs all eight: Edge0, PolyStrata and NInfer are built on it from pinned source, Basalt comes from its archive.
    await expect(page.locator('[data-route="automatic"]')).toHaveCount(8);
    await expect(page.locator('[data-route="adopt"]')).toHaveCount(0);
    await expect(card(page, 'llama-cpp').getByText('Installs automatically')).toBeVisible();
    await expect(card(page, 'llama-cpp').getByText('Tested version b12359')).toBeVisible();
    await expect(card(page, 'strata').getByText('Installs automatically')).toBeVisible();
    await expect(card(page, 'strata').getByText('Tested version 0.9.2')).toBeVisible();
    for (const backend of ['polystrata', 'edge0', 'ninfer']) await expect(card(page, backend).getByText('Installs automatically')).toBeVisible();
    // Where the product has no recipe the person brings the engine.
    await sayAdopt(page, ['polystrata', 'edge0', 'ninfer']);
    await expect(page.locator('[data-route="automatic"]')).toHaveCount(5);
    await expect(page.locator('[data-route="adopt"]')).toHaveCount(3);
    await expect(card(page, 'polystrata').getByText('Only if PolyStrata is already on this PC. Inference Brain cannot install it yet.')).toBeVisible();
  });

  test('the same step in German', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=de');
    expect(await order(page)).toEqual(BACKENDS);
    await expect(card(page, 'strata').getByText('Empfohlen', { exact: true })).toHaveCount(1);
    await expect(page.getByText('Empfohlen', { exact: true })).toHaveCount(1);
    await expect(page.locator('[data-why="strata"]')).toContainText('Gebaut für große Mixture-of-Experts-Modelle (MoE)');
    await expect(card(page, 'strata').getByText('Wird automatisch installiert')).toBeVisible();
    await expect(card(page, 'polystrata').getByText('Wird automatisch installiert')).toBeVisible();
    await sayAdopt(page, ['polystrata']);
    await expect(card(page, 'polystrata').getByText('Nur wenn PolyStrata schon auf diesem PC ist. Inference Brain kann es noch nicht selbst installieren.')).toBeVisible();
    await card(page, 'polystrata').click();
    await expect(page.locator('footer').getByRole('button', { name: 'Stattdessen Strata installieren' })).toBeVisible();
    await expect(card(page, 'llama-cpp').getByText('Wird automatisch installiert')).toBeVisible();
    await expect(page.getByText(/Keine Messung vergleicht die Engines auf solcher Hardware/)).toBeVisible();
  });
});

test.describe('the primary button follows the route of the chosen card', () => {
  test('an engine that is adopted opens the adopt dialog, and an engine that is installed installs', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    // Strata installs by itself on this PC and is the first of the ranking.
    await expect(primary(page)).toHaveText('Install and continue');
    // PolyStrata is built on a Linux PC, so it installs; it is adopted where the product has no recipe for it.
    await card(page, 'polystrata').click();
    await expect(primary(page)).toHaveText('Install and continue');
    await sayAdopt(page, ['polystrata']);
    await card(page, 'polystrata').click();
    await expect(primary(page)).toHaveText('Adopt installation');
    await primary(page).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    // Nothing was registered or installed by looking.
    expect((await calls(page)).filter((call) => call.startsWith('dispatch ') && call !== 'dispatch find_install_plan')).toEqual([]);
    await card(page, 'llama-cpp').click();
    await expect(primary(page)).toHaveText('Install and continue');
    await expect(primary(page)).toBeEnabled();
  });

  test('beside an engine the person has to bring, the engine that installs itself is one press away', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayAdopt(page, ['polystrata']);
    await card(page, 'polystrata').click();
    const instead = page.locator('footer').getByRole('button', { name: 'Install Strata instead' });
    await expect(instead).toBeVisible();
    // The primary stays the last button of the footer, and the way back the first.
    await expect(primary(page)).toHaveText('Adopt installation');
    await expect(instead).toBeEnabled();
    await instead.click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Choose a model', { timeout: 15_000 });
    const sent = (await calls(page)).filter((call) => call.startsWith('dispatch ') && call !== 'dispatch find_install_plan');
    expect(sent).toEqual(['dispatch install_runtime']);
  });

  test('the alternative is gone once the engine that installs itself is the one chosen', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await card(page, 'llama-cpp').click();
    await expect(page.locator('footer').getByRole('button')).toHaveCount(2);
  });

  test('the llama-server the scan found is offered whichever card is chosen, and the plain adopt link is not offered twice', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayAdopt(page, ['polystrata']);
    await card(page, 'polystrata').click();
    await expect(page.getByRole('button', { name: 'Use the llama-server found on this PC' })).toBeVisible();
    // The primary button adopts already: no second button that does the same.
    await expect(page.getByRole('button', { name: 'Adopt an existing installation' })).toHaveCount(0);
    await card(page, 'llama-cpp').click();
    await expect(page.getByRole('button', { name: 'Adopt an existing installation' })).toBeVisible();
    await page.getByRole('button', { name: 'Use the llama-server found on this PC' }).click();
    // The library looks at the program while the dialog opens (the folder flow): the program shows once it has answered.
    await expect.poll(() => dialogValues(page)).toContain('/usr/local/bin/llama-server');
  });

  test('a Strata install the scan found is what the adopt dialog starts with', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en&found=strata');
    await card(page, 'strata').click();
    await expect(card(page, 'strata')).toBeChecked();
    // Strata installs by itself here, so adopting the one the scan found is the shortcut beside the install.
    await expect(primary(page)).toHaveText('Install and continue');
    await page.getByRole('button', { name: 'Use the Strata found on this PC' }).click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await expect.poll(() => dialogValues(page)).toContain('/opt/strata/bin/strata-server');
    await settled(page);
    await page.screenshot({ path: shotPath('r2c', 'engine-step', 'en-found-strata-adopt-dialog') });
    await page.keyboard.press('Escape');
    // Nothing is adopted by looking.
    expect((await calls(page)).filter((call) => call === 'dispatch adopt_runtime')).toEqual([]);
  });

  test('pressing the button twice at once starts one installation', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await card(page, 'llama-cpp').click();
    await expect(primary(page)).toBeEnabled();
    // Two presses in one tick, before the page has drawn the first one's busy state.
    await primary(page).evaluate((button) => {
      (button as HTMLButtonElement).click();
      (button as HTMLButtonElement).click();
    });
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Choose a model', { timeout: 15_000 });
    const installs = (await calls(page)).filter((call) => call === 'dispatch install_runtime');
    expect(installs).toHaveLength(1);
  });

  test('on Windows all eight engines offer an installation on the RTX 5090 fixture', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en&platform=windows');
    await card(page, 'strata').click();
    await expect(card(page, 'strata')).toBeChecked();
    for (const backend of ['strata', 'llama-cpp', 'ninfer', 'polystrata', 'edge0', 'basalt', 'vllm', 'freetoken']) {
      const engine = card(page, backend);
      await expect(engine).toBeEnabled();
      await engine.click();
      await expect(primary(page)).toHaveText('Install and continue');
    }
  });
});

test.describe('the recommendation follows the machine and the measurements', () => {
  test.use({ viewport: { width: 1280, height: 1200 } });

  test('a newer llama.cpp build that measured faster moves the recommendation, and the reason carries the figure and the build', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await expect(card(page, 'strata')).toBeChecked();
    await expect(page.getByText('Recommended', { exact: true })).toHaveCount(1);
    await sayRanking(page, 'nvidia_linux_llama_newer_build_faster');
    // llama.cpp and Strata trade the slots they held; PolyStrata, Edge0, Basalt and NInfer, which were not compared, keep theirs.
    await expect.poll(() => order(page)).toEqual(['llama-cpp', 'polystrata', 'edge0', 'basalt', 'ninfer', 'strata', 'vllm', 'freetoken']);
    // The pair that was shown stays chosen (Strata's), and its card says it comes from the recommendation of the pair:
    // the ranking has moved on, so the card is no longer "Recommended" as an engine.
    await expect(card(page, 'strata')).toBeChecked();
    await expect(card(page, 'strata').getByText('From the recommendation', { exact: true })).toHaveCount(1);
    await expect(page.getByText('Recommended', { exact: true })).toHaveCount(0);
    // A whole rate is written whole, a build the product does not install says so, and an engine has its name.
    await expect(page.locator('[data-why="llama-cpp"]')).toContainText('Fastest in a measurement: 130 tokens per second (version b12000)');
    await expect(page.locator('[data-note="llama-cpp"]')).toContainText('The measurement used another version of the engine than the one used here');
    await expect(page.locator('[data-why="strata"]')).toContainText('In a measurement slower than llama.cpp: 100 tokens per second (version 0.1.65)');
    await expect(page.getByText(/The order follows measurements where there are some/)).toBeVisible();
    await expect(primary(page)).toHaveText('Install and continue');
    await settled(page);
    await page.screenshot({ path: shotPath('r2c', 'engine-step', 'en-measured-llama-newer-1280x1200') });
  });

  test('an AMD card: llama.cpp leads and the NVIDIA engines stay listed, not available, with the reason', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayRanking(page, 'amd_linux');
    await expect.poll(() => order(page)).toEqual(['llama-cpp', 'freetoken', 'vllm', 'ninfer', 'strata', 'polystrata', 'edge0', 'basalt']);
    await expect(card(page, 'llama-cpp')).toBeChecked();
    for (const backend of ['vllm', 'ninfer', 'strata', 'polystrata', 'edge0', 'basalt']) await expect(card(page, backend)).toBeDisabled();
    await expect(page.getByText('it needs a graphics card from NVIDIA.')).toHaveCount(6);
    await settled(page);
    await page.screenshot({ path: shotPath('r2c', 'engine-step', 'en-amd-1280x1200') });
  });

  test('no graphics card: llama.cpp runs on the processor and says so', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayRanking(page, 'cpu_only_linux');
    await expect(card(page, 'llama-cpp')).toBeChecked();
    await expect(page.locator('[data-note="llama-cpp"]')).toContainText('No graphics card found; runs on the processor');
  });

  test('a system the product does not run on: nothing to choose, and the button says so', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayRanking(page, 'mac');
    await expect.poll(async () => page.getByRole('radio').evaluateAll((radios) => radios.every((radio) => radio.hasAttribute('disabled') || radio.getAttribute('aria-disabled') === 'true'))).toBe(true);
    await expect(primary(page)).toBeDisabled();
    await expect(primary(page)).toHaveText('Not available');
    await expect(page.getByText('No engine can be used on this PC.')).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('r2c', 'engine-step', 'en-unsupported-system-1280x1200') });
  });

  test('the build the product installs, measured slower, leaves Strata on top', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await card(page, 'strata').click();
    await sayRanking(page, 'nvidia_linux_llama_pinned_build_slower');
    await expect(card(page, 'strata')).toBeChecked();
    await expect(page.locator('[data-why="llama-cpp"]')).toContainText('In a measurement slower than Strata: 60 tokens per second (version b12359)');
    await expect(page.locator('[data-note="llama-cpp"]')).toHaveCount(0);
  });

  test('measurements that could not be read are said, and the declared order stays', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayRanking(page, 'nvidia_linux_measurements_unreadable');
    await expect(page.getByText('The measurements could not be read.')).toBeVisible();
    await expect(card(page, 'strata')).toBeChecked();
  });

  test('a recipe file that could not be read is left out and counted', async ({ page }) => {
    await openEngineStep(page, 'scenario=empty&lang=en');
    await sayRanking(page, 'nvidia_linux_one_file_skipped');
    await expect(page.getByText('One measurement file could not be read and was left out.')).toBeVisible();
    await expect(card(page, 'strata')).toBeChecked();
  });
});

/** An engine of `backend` is set up on a machine that has none, the way a person adopts one. */
async function adoptEngine(page: Page, backend: 'strata' | 'llama-cpp', language: 'en' | 'de' = 'en'): Promise<void> {
  // The library has no recommendation here (`pairs=off`): an engine and no model resume at the model step.
  await page.goto(`/?scenario=empty&lang=${language}&pairs=off#/models`);
  await ready(page);
  await page.evaluate(async (engine) => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch(action: unknown): Promise<string> };
    await api.dispatch({
      action: 'adopt_runtime',
      registration: { id: `${engine}-1`, backend: engine, label: engine, version: '0.9.2', program: `/opt/${engine}/bin/server`, runtime_dir: null, ownership: 'adopted', source: null, integrity: null, previous: [] },
    });
  }, backend);
  await page.evaluate(() => {
    window.location.hash = '#/wizard';
  });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText(/Choose a model|Modell wählen/);
}

test.describe('a model file added for an engine that packs it (Strata)', () => {
  test('is added, and the add prepares its pack: nothing holds it back at the model step', async ({ page }) => {
    await adoptEngine(page, 'strata');
    await expect(page.getByRole('main').getByRole('alert')).toHaveCount(0);
    await page.getByRole('button', { name: 'Choose a file' }).click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'dispatch register_model')).toHaveLength(1);
  });

  test('and the same in German', async ({ page }) => {
    await adoptEngine(page, 'strata', 'de');
    await expect(page.getByRole('main').getByRole('alert')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Datei wählen' })).toBeEnabled();
  });

  test('a model of the catalog that was configured for the engine is taken as it is', async ({ page }) => {
    await adoptEngine(page, 'strata');
    // A row of the catalog for Strata with a `.gguf` file: its pack and the rest are its own arguments.
    await page.evaluate(async () => {
      const api = Reflect.get(window, 'ibFixture') as { dispatch(action: unknown): Promise<string> };
      await api.dispatch({
        action: 'register_model',
        draft: { key: 'strata-model', display_name: 'Strata model', backend: 'strata', runtime_id: 'strata-1', artifact: '~/models/x/x-q4.gguf', model_ref: null, context: 8192, fields: {} },
      });
    });
    // The sidebar's announcement ("Strata model: Not loaded") names the model as well: the row is the exact text.
    await expect(page.getByText('Strata model', { exact: true })).toBeVisible();
    await expect(primary(page)).toBeEnabled();
    await primary(page).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Memory and speed');
  });

  test('an engine that reads the file as it is holds nothing back', async ({ page }) => {
    await adoptEngine(page, 'llama-cpp');
    await expect(page.getByRole('main').getByRole('alert')).toHaveCount(0);
    await page.getByRole('button', { name: 'Choose a file' }).click();
    await expect.poll(async () => (await calls(page)).filter((call) => call === 'dispatch register_model')).toHaveLength(1);
  });
});

test.describe('an engine that is there', () => {
  test('keeps the word that a measurement used another version than the registered one, and shows no set-up cautions', async ({ page }) => {
    await page.goto('/?scenario=ready&lang=en#/wizard');
    await ready(page);
    await sayRanking(page, 'nvidia_linux_llama_newer_build_faster');
    const steps = page.getByRole('navigation').filter({ has: page.locator('[aria-current="step"]') });
    await steps.getByRole('button').nth(2).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Choose an engine');
    await expect(card(page, 'llama-cpp')).toBeChecked();
    await expect(page.locator('[data-note="llama-cpp"]')).toContainText('The measurement used another version of the engine than the one used here');
    // Strata is there too: what it takes to set it up is not said again. Edge0, which the scenario
    // has no build of, is built on a Linux PC, so no engine is left to adopt.
    await expect(page.locator('[data-note="strata"]')).toHaveCount(0);
    await expect(page.locator('[data-route="adopt"]')).toHaveCount(0);
    await expect(card(page, 'edge0').locator('[data-route="automatic"]')).toHaveCount(1);
  });
});

test.describe('the step as a person meets it', () => {
  test.use({ viewport: { width: 1280, height: 800 } });

  for (const lang of LANGS) {
    test(`no overflow, no serious accessibility problem and a picture in ${lang}`, async ({ page }) => {
      await openEngineStep(page, `scenario=empty&lang=${lang}`);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('r2c', 'engine-step', `${lang}-1280x800`) });
      // The whole list in one picture: the step scrolls inside the window, so the window is made tall.
      await page.setViewportSize({ width: 1280, height: 1200 });
      await settled(page);
      await page.screenshot({ path: shotPath('r2c', 'engine-step', `${lang}-1280x1200`) });
    });
  }
});
