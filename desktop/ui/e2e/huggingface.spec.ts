import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { calls, chooseManually, overflow, refuseNext, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The Hugging Face search and download: the panel in "Add a model" (Models) and in the model step of
// the setup wizard. Structure is asserted, and the six rules the task names run by their names. The
// fixture hub (`fixtureHuggingFace.ts`) has invented repositories; no spec reaches the network, and
// every request outside the page's own origin is aborted and fails the spec that made it.
//
// `?hf=` sets the pace of a download: `fast` ends in about a second, `hold` stops at 40 % until it is
// cancelled, and the default takes five seconds. Screenshots go to target/desktop-shots/huggingface/
// for the visual protocol:
//   huggingface-<state>-<theme>-<lang>.png         1440 x 900
//   huggingface-<state>-<theme>-<lang>-small.png   800 x 520
//   huggingface-wizard-<state>-<theme>-<lang>.png  the model step of the wizard, the same sizes

type Theme = (typeof THEMES)[number];
type Lang = (typeof LANGS)[number];

const ASTER = 'acme-labs/Aster-35B-A3B-GGUF';
const GARNET = 'acme-labs/Garnet-7B-GGUF';
const GATED = 'northwind-ai/Cedar-14B-gated-GGUF';
const DUNE = 'acme-labs/Dune-Scout-17B-16E-Instruct-GGUF';
const CANARY = 'ib_test_canary_9f8e7d6c5b4a39281716';

interface Dispatched {
  readonly action: string;
  readonly [key: string]: unknown;
}

/** Opens the Models page, the "Add a model" panel and its Hugging Face tab. */
async function openHub(page: Page, query: string, theme: Theme = 'dark'): Promise<Locator> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await page.evaluate(() => {
    // Every action the page sends, with its arguments, for the specs that check what was asked of the hub.
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: Dispatched) => Promise<string> };
    const sent: Dispatched[] = [];
    const original = api.dispatch.bind(api);
    Reflect.set(window, 'ibSent', sent);
    api.dispatch = (action) => {
      sent.push(structuredClone(action));
      return original(action);
    };
  });
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await expect(panel).toBeVisible();
  await panel.getByRole('tab').last().click();
  await expect(panel.getByRole('search')).toBeVisible();
  return panel;
}

function sent(page: Page): Promise<Dispatched[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibSent') as Dispatched[])]);
}

async function sentOf(page: Page, action: string): Promise<Dispatched[]> {
  return (await sent(page)).filter((entry) => entry.action === action);
}

const searchBox = (panel: Locator): Locator => panel.getByRole('searchbox');
const results = (panel: Locator): Locator => panel.getByRole('region', { name: 'Search results' });

async function search(panel: Locator, term: string): Promise<void> {
  await searchBox(panel).fill(term);
  await searchBox(panel).press('Enter');
}

/** Searches for `term` and opens `repo` (its name button), as a person clicks it. */
async function openRepo(panel: Locator, term: string, repo: string): Promise<void> {
  await search(panel, term);
  await expect(results(panel)).toBeVisible();
  await results(panel).getByRole('button', { name: repo.split('/')[1] ?? repo, exact: true }).click();
  await expect(panel.getByRole('heading', { level: 3, name: repo.split('/')[1] ?? repo })).toBeVisible();
}

const download = (panel: Locator): Locator => panel.getByRole('button', { name: /^Download( |$)/ });

/** The page is calm: nothing that ends is still moving, so a shot and the contrast check are honest. */
async function judge(page: Page, name: string, theme: Theme, lang: Lang): Promise<void> {
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page), name).toEqual([]);
  await page.screenshot({ path: shotPath('huggingface', 'huggingface', `${name}-${theme}-${lang}`) });
  const size = page.viewportSize();
  await page.setViewportSize({ width: 800, height: 520 });
  await settled(page);
  expect(await overflow(page), `${name} small`).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('huggingface', 'huggingface', `${name}-${theme}-${lang}-small`) });
  if (size !== null) await page.setViewportSize(size);
  await settled(page);
}

test.describe('add a model, from Hugging Face', () => {
  test('a released model opens its exact file and uses the matching local engine', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await panel.getByRole('combobox', { name: 'Models by engine release' }).click();
    await page.getByRole('option', { name: 'Domyn Edge 4B SFT' }).click();
    await expect(panel.getByRole('radio', { checked: true })).toContainText('Domyn-Edge-SFT.Q4_K_M.gguf');
    expect(await sentOf(page, 'download_model')).toHaveLength(0);
    await download(panel).click();
    await expect.poll(() => sentOf(page, 'download_model')).toMatchObject([{
      repo: 'prithivMLmods/Domyn-Edge-SFT-GGUF',
      file: 'Domyn-Edge-SFT.Q4_K_M.gguf',
      add: { backend: 'llama-cpp', runtime_id: 'llama-cpp-b12774' },
    }]);
  });

  test('a Basalt release choice opens its pack and asks for Basalt when the PC has another engine', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await panel.getByRole('combobox', { name: 'Models by engine release' }).click();
    await page.getByRole('option', { name: 'Gemma 4 26B A4B IT · NVFP4/FP8' }).click();
    await expect(panel.getByRole('radio', { checked: true })).toContainText('Gemma-4-26B-A4B-it-NVFP4-F8.basalt');
    await expect(panel.getByText(/install or update Basalt 0.6.0/u)).toBeVisible();
    await expect(download(panel)).toBeDisabled();
  });

  test('search_is_explicit_and_never_runs_on_typing_without_enter', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    // The notice comes first, before anything is asked.
    await expect(panel.getByText('This contacts huggingface.co.')).toBeVisible();

    await searchBox(panel).pressSequentially('aster', { delay: 60 });
    await page.waitForTimeout(700);
    expect(await sentOf(page, 'search_models')).toEqual([]);
    expect(await calls(page)).not.toContain('dispatch search_models');
    await expect(results(panel)).toBeHidden();

    await searchBox(panel).press('Enter');
    await expect(results(panel)).toBeVisible();
    expect(await sentOf(page, 'search_models')).toEqual([{ action: 'search_models', query: 'aster' }]);

    // The button does the same, and so does nothing else: another word, another press.
    await searchBox(panel).fill('borealis');
    await page.waitForTimeout(300);
    expect(await sentOf(page, 'search_models')).toHaveLength(1);
    await panel.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(results(panel).getByRole('button', { name: 'borealis-27b-it-GGUF' })).toBeVisible();
    expect(await sentOf(page, 'search_models')).toHaveLength(2);

    // An empty search says what is missing and sends nothing.
    await searchBox(panel).fill('   ');
    await searchBox(panel).press('Enter');
    await expect(panel.getByText('Enter a word to search for.')).toBeVisible();
    await expect(searchBox(panel)).toHaveAttribute('aria-invalid', 'true');
    expect(await sentOf(page, 'search_models')).toHaveLength(2);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('the_licence_is_shown_before_the_download', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await openRepo(panel, 'aster', ASTER);
    const licence = panel.getByRole('region', { name: 'Licence' });
    await expect(licence).toContainText('apache-2.0');
    await expect(licence).toContainText('read it there before you use it');
    // It sits above the button that downloads, in reading order, and nothing has been asked of the hub yet.
    const order = await panel.evaluate((element) => {
      const text = element.querySelector('#hf-licence');
      const button = [...element.ownerDocument.querySelectorAll('button')].find((candidate) => /^Download \d/.test(candidate.textContent));
      return text !== null && button !== undefined ? Boolean(text.compareDocumentPosition(button) & Node.DOCUMENT_POSITION_FOLLOWING) : false;
    });
    expect(order).toBe(true);
    expect(await sentOf(page, 'download_model')).toEqual([]);

    // A card that records no licence is not downloaded, and says why beside the disabled button.
    await panel.getByRole('button', { name: 'Back to results' }).click();
    await search(panel, 'halo');
    await results(panel).getByRole('button', { name: 'halo-e4b-it-GGUF' }).click();
    await expect(panel.getByText('records no licence, so this app will not download it')).toBeVisible();
    await expect(download(panel)).toBeDisabled();
    await expect(panel.getByText('No licence is recorded on the model page, so it is not downloaded.')).toBeVisible();
    expect(await sentOf(page, 'download_model')).toEqual([]);
  });

  test('the_chosen_quant_states_why', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await search(panel, 'aster');
    // In the list: the chosen quant and its size, and the verdict in words.
    const row = results(panel).getByRole('listitem').first();
    await expect(row).toContainText('Q5_K_M · 25.1');
    // A check of the file's size against the card, said as one; the tooltip names the Models screen's own verdict.
    await expect(row.getByText('File fits the graphics card', { exact: true })).toHaveAttribute('title', /^Only the file’s size against the memory of the graphics card\./);
    await expect(row.getByRole('img')).toHaveAttribute('aria-label', /Q5_K_M \(25\.1.GB\) is chosen for this PC/);

    await row.getByRole('button', { name: 'Aster-35B-A3B-GGUF' }).click();
    // In the repository: it is the checked one, first, tagged, with the library's reason under it.
    const chosen = panel.getByRole('radio', { checked: true });
    await expect(chosen).toContainText('Q5_K_M');
    await expect(chosen).toContainText('Chosen by file size');
    await expect(panel.getByText('Why this one')).toBeVisible();
    await expect(panel.getByText(/The check keeps 2\sGB free/)).toBeVisible();
    await expect(panel.getByText(/15\sGB of VRAM is currently free/)).toBeVisible();
    await expect(panel.getByRole('radio', { name: /Q2_K.*Smaller option for currently free VRAM/ })).toBeEnabled();
    await expect(panel.getByRole('button', { name: /^Download 25\.1/ })).toBeEnabled();

    // Another version can be chosen; the button follows it. One larger than the card the check
    // compares with needs the person's word first.
    await panel.getByRole('radio', { name: /Q8_0/ }).click();
    await expect(panel.getByText(/larger than the memory it is compared with above/)).toBeVisible();
    await expect(panel.getByRole('button', { name: /^Download 37\.6/ })).toBeDisabled();
    await panel.getByRole('checkbox', { name: 'Download it anyway' }).click();
    await expect(panel.getByRole('button', { name: /^Download 37\.6/ })).toBeEnabled();

    // Where nothing fits no version is chosen, the reason says so, and the person decides.
    await panel.getByRole('button', { name: 'Back to results' }).click();
    await search(panel, 'dune');
    await results(panel).getByRole('button', { name: 'Dune-Scout-17B-16E-Instruct-GGUF' }).click();
    await expect(panel.getByRole('radio', { checked: true })).toHaveCount(0);
    await expect(panel.getByText('Why none is chosen')).toBeVisible();
    await expect(panel.getByText(/^This compares file sizes only: no version’s file is smaller than that memory./)).toBeVisible();
    await expect(download(panel)).toBeDisabled();
    await expect(panel.getByText('Choose a version first.')).toBeVisible();
    expect(DUNE).toContain('Dune');
  });

  test('a_failed_checksum_is_shown_in_words_and_the_file_is_gone', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await openRepo(panel, 'garnet', GARNET);
    // The version with no published checksum cannot be chosen, and says so.
    await expect(panel.getByText('publishes no checksum for this file')).toBeVisible();
    await expect(panel.getByRole('radio', { name: /Q8_0/ })).toBeDisabled();
    await panel.getByRole('radio', { name: /Q4_K_M/ }).click();
    await download(panel).click();
    const alert = panel.getByRole('alert');
    await expect(alert).toContainText('The checksum did not match', { timeout: 15_000 });
    await expect(alert).toContainText('The file was deleted. Nothing was written to your models folder.');
    await expect(alert).toContainText('the file was deleted and nothing was written to the models folder');
    // Nothing was added: no catalog row, and the registering action was never sent.
    expect(await sentOf(page, 'register_model')).toEqual([]);
    const models = await page.evaluate(() => (Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<{ catalog: { models: unknown[] } }> }).productSnapshot().then((snapshot) => snapshot.catalog.models.length));
    expect(models).toBe(9);
    await panel.getByRole('button', { name: 'Back' }).click();
    await expect(panel.getByRole('radio', { name: /Q4_K_M/ })).toBeVisible();
  });

  test('progress_and_cancel', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=hold');
    await openRepo(panel, 'aster', ASTER);
    await panel.getByRole('button', { name: /^Download 25\.1/ }).click();
    // While the bytes arrive: the stage, the percent and the amount in words, and the bar.
    await expect(panel.getByText('Downloading', { exact: true })).toBeVisible();
    const bar = panel.getByRole('progressbar', { name: 'Download progress' });
    await expect(panel.getByText(/^40\s?%/)).toBeVisible();
    await expect(panel.getByText(/10\.\d.GB of 25\.1.GB/)).toBeVisible();
    await expect(bar).toHaveAttribute('aria-valuenow', '40');
    expect(await sentOf(page, 'download_model')).toHaveLength(1);
    const first = (await sentOf(page, 'download_model'))[0];
    expect(first).toMatchObject({ repo: ASTER, file: 'aster-35b-a3b-Q5_K_M.gguf' });
    expect(String(first?.expected_sha256)).toMatch(/^[0-9a-f]{64}$/);
    // The shot of the middle of a download, and then the way out of it.
    await judge(page, 'running', 'dark', 'en');
    await panel.getByRole('button', { name: 'Cancel download' }).click();
    await expect(panel.getByRole('alert')).toContainText('Download cancelled');
    await expect(panel.getByRole('alert')).toContainText('The partial file was deleted. Nothing was written to your models folder.');
    expect(await calls(page)).toContain('cancelJob');
    expect(await sentOf(page, 'register_model')).toEqual([]);
    await panel.getByRole('button', { name: 'Back' }).click();
    await expect(panel.getByRole('radio', { checked: true })).toContainText('Q5_K_M');
  });

  test('the_hf_token_field_is_write_only', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await panel.getByRole('button', { name: /Hugging Face token/ }).click();
    const field = panel.getByLabel('Token', { exact: true });
    await expect(field).toHaveAttribute('type', 'password');
    await expect(field).toHaveValue('');
    await field.fill(CANARY);
    await panel.getByRole('button', { name: 'Save token' }).click();
    await expect(panel.getByText('Saved in the system keyring. It is not shown again.')).toBeVisible();
    // It went to the credential door under its own name, once, and the field is empty again.
    const stored = await sentOf(page, 'store_credential');
    expect(stored).toEqual([{ action: 'store_credential', name: 'huggingface-token', value: CANARY }]);
    await expect(field).toHaveValue('');
    expect(await page.content()).not.toContain(CANARY);
    // No store, event, job or label of the app holds it, and closing and opening the panel finds the field empty.
    const everywhere = await page.evaluate(() => {
      const api = Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<unknown> };
      return api.productSnapshot().then((snapshot) => JSON.stringify(snapshot) + document.body.innerHTML + JSON.stringify(localStorage) + JSON.stringify(sessionStorage));
    });
    expect(everywhere).not.toContain(CANARY);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    await page.getByRole('button', { name: /^Add model/ }).first().click();
    await page.getByRole('dialog').getByRole('tab').last().click();
    const toggle = page.getByRole('dialog').getByRole('button', { name: /Hugging Face token/ });
    if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click();
    await expect(page.getByRole('dialog').getByLabel('Token', { exact: true })).toHaveValue('');
    // An empty field says what is missing and sends nothing more.
    await page.getByRole('dialog').getByRole('button', { name: 'Save token' }).click();
    await expect(page.getByRole('dialog').getByText('Paste the token first.')).toBeVisible();
    expect(await sentOf(page, 'store_credential')).toHaveLength(1);
  });

  test('a_verified_download_is_added_to_the_models_in_place', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await openRepo(panel, 'borealis', 'acme-labs/borealis-27b-it-GGUF');
    await panel.getByRole('radio', { name: /Q4_K_M/ }).click();
    await download(panel).click();
    await expect(panel.getByText('Downloaded and checked')).toBeVisible({ timeout: 15_000 });
    await expect(panel.getByText(/matches the checksum Hugging Face publishes/)).toBeVisible();
    await expect(panel.getByText('borealis-27b is added to your models.')).toBeVisible();
    // The download asked for the row, and the library wrote it: the panel sent no `register_model`.
    expect(await sentOf(page, 'register_model')).toEqual([]);
    const [asked] = await sentOf(page, 'download_model');
    expect(asked).toMatchObject({ add: { key: 'borealis-27b-2', display_name: 'borealis-27b', backend: 'llama-cpp', context: 32768 } });
    expect(Object.keys(asked?.add ?? {}).sort()).toEqual(['backend', 'context', 'display_name', 'fields', 'key', 'runtime_id']);
    const row = await page.evaluate(() =>
      (Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<{ catalog: { models: { key: string; model_ref: string | null; artifact: string }[] } }> })
        .productSnapshot()
        .then((snapshot) => snapshot.catalog.models.find((model) => model.key === 'borealis-27b-2')),
    );
    expect(row).toMatchObject({
      model_ref: 'acme-labs/borealis-27b-it-GGUF',
      artifact: '~/.local/share/inference-brain/models/acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf',
    });
    // F9: leaving the panel opens the model the download wrote, so the person lands where the model
    // is: its own page, with the row's name in its head.
    await panel.getByRole('button', { name: 'Done' }).click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(page).toHaveURL(/#\/models\/borealis-27b-2$/);
    await expect(page.getByRole('heading', { level: 1 })).toContainText('borealis-27b');
  });

  test('a_gated_model_says_so_and_downloads_once_a_token_is_stored', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await openRepo(panel, 'cedar-14b-gated', GATED);
    await expect(panel.getByText('This model is gated')).toBeVisible();
    await download(panel).click();
    await expect(panel.getByRole('alert')).toContainText('The download did not start', { timeout: 15_000 });
    await expect(panel.getByRole('alert')).toContainText('is gated');
    await expect(panel.getByRole('alert')).toContainText('Nothing was downloaded.');
    await panel.getByRole('button', { name: 'Back' }).click();
    // The token field is right there, in the gated section.
    await panel.getByRole('button', { name: /Hugging Face token/ }).click();
    await panel.getByLabel('Token', { exact: true }).fill(CANARY);
    await panel.getByRole('button', { name: 'Save token' }).click();
    await expect(panel.getByText('Saved in the system keyring.')).toBeVisible();
    await download(panel).click();
    await expect(panel.getByText('Downloaded and checked')).toBeVisible({ timeout: 15_000 });
  });

  test('a_search_that_fails_says_its_words_and_can_be_tried_again; a search with no hits says so', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await refuseNext(page, 'cannot reach `huggingface.co`: the connection was refused', 'job');
    await search(panel, 'aster');
    await expect(panel.getByRole('alert')).toContainText('The search failed: cannot reach `huggingface.co`: the connection was refused');
    await panel.getByRole('button', { name: 'Try again' }).click();
    await expect(results(panel)).toBeVisible();
    await search(panel, 'zzzzzz');
    await expect(panel.getByText('Nothing found for “zzzzzz”')).toBeVisible();
    // The shell itself refusing the command reads the same.
    await refuseNext(page, 'The window may not ask for this.', 'rejection');
    await search(panel, 'aster');
    await expect(panel.getByRole('alert')).toContainText('The window may not ask for this.');
  });

  test('a_search_can_be_cancelled', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en');
    await search(panel, 'aster');
    await panel.getByRole('button', { name: 'Cancel search' }).click();
    await expect(panel.getByText('The search was cancelled.')).toBeVisible();
    expect(await calls(page)).toContain('cancelJob');
  });

  test('closing_the_panel_does_not_stop_a_download_and_opening_it_finds_it_again', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=hold');
    await openRepo(panel, 'aster', ASTER);
    await download(panel).click();
    await expect(panel.getByText(/^40\s?%/)).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    expect(await calls(page)).not.toContain('cancelJob');
    // It opens on the Hugging Face tab, on the download that is still there.
    await page.getByRole('button', { name: /^Add model/ }).first().click();
    const again = page.getByRole('dialog');
    await expect(again.getByRole('tab', { name: 'Hugging Face' })).toHaveAttribute('aria-selected', 'true');
    await expect(again.getByText(/^40\s?%/)).toBeVisible();
    await again.getByRole('button', { name: 'Cancel download' }).click();
    await expect(again.getByRole('alert')).toContainText('Download cancelled');
  });

  test('without_an_engine_the_download_is_off_and_says_why', async ({ page }) => {
    const panel = await openHub(page, 'scenario=empty&lang=en&hf=fast');
    await openRepo(panel, 'aster', ASTER);
    await expect(download(panel)).toBeDisabled();
    await expect(panel.getByText('No engine is set up yet, so a downloaded file could not be added.')).toBeVisible();
    expect(await sentOf(page, 'download_model')).toEqual([]);
  });

  test('the focus follows the views: a repository takes it, and the list gives it back to the row', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await search(panel, 'aster');
    await results(panel).getByRole('button', { name: 'Aster-35B-A3B-GGUF' }).click();
    await expect(panel.getByRole('heading', { level: 3, name: 'Aster-35B-A3B-GGUF' })).toBeFocused();
    await panel.getByRole('button', { name: 'Back to results' }).click();
    await expect(results(panel).getByRole('button', { name: 'Aster-35B-A3B-GGUF' })).toBeFocused();
    await results(panel).getByRole('button', { name: 'Aster-35B-A3B-GGUF' }).click();
    await page.getByRole('dialog').getByRole('button', { name: /^Download 25\.1/ }).click();
    await expect(panel.getByRole('heading', { level: 3, name: 'Q5_K_M' })).toBeFocused();
  });

  test('the tabs keep what was typed on the other tab', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await search(panel, 'aster');
    await expect(results(panel)).toBeVisible();
    await panel.getByRole('tab', { name: 'On this PC' }).click();
    await panel.getByRole('textbox', { name: 'Name' }).fill('A name');
    await panel.getByRole('tab', { name: 'Hugging Face' }).click();
    await expect(results(panel)).toBeVisible();
    await expect(searchBox(panel)).toHaveValue('aster');
    await panel.getByRole('tab', { name: 'On this PC' }).click();
    await expect(panel.getByRole('textbox', { name: 'Name' })).toHaveValue('A name');
  });
});

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the panel in ${theme} and ${lang}: every state fits at 1440 x 900 and 800 x 520, clean`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      const panel = await openHub(page, `scenario=ready&lang=${lang}&hf=hold`, theme);
      await judge(page, 'idle', theme, lang);

      await searchBox(panel).fill('a');
      await searchBox(panel).press('Enter');
      await expect(panel.getByRole('listitem').first()).toBeVisible();
      await judge(page, 'results', theme, lang);

      await panel.getByRole('listitem').first().getByRole('button').first().click();
      await expect(panel.getByRole('radio').first()).toBeVisible();
      await judge(page, 'detail', theme, lang);

      await panel.getByRole('button', { name: /\d/ }).last().click();
      await expect(panel.getByRole('progressbar')).toBeVisible();
      await expect(panel.locator('[aria-busy="true"]').first()).toBeVisible();
      await expect.poll(() => panel.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('40');
      await judge(page, 'running', theme, lang);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

for (const theme of THEMES) {
  for (const lang of ['en', 'de'] as const) {
    test(`the end of a download in ${theme} and ${lang}: verified and added, failed the checksum, clean`, async ({ page }) => {
      const panel = await openHub(page, `scenario=ready&lang=${lang}&hf=fast`, theme);
      await searchBox(panel).fill('borealis');
      await searchBox(panel).press('Enter');
      await panel.getByRole('listitem').first().getByRole('button').first().click();
      await panel.getByRole('button', { name: /\d/ }).last().click();
      await expect(panel.getByRole('status').filter({ hasText: /borealis-27b/ })).toBeVisible({ timeout: 15_000 });
      await judge(page, 'done', theme, lang);

      await panel.getByRole('button').filter({ hasText: /^(Back to results|Zurück zu den Treffern)$/ }).click();
      await panel.getByRole('button').filter({ hasText: /^(Back to results|Zurück zu den Treffern)$/ }).click();
      await searchBox(panel).fill('garnet');
      await searchBox(panel).press('Enter');
      await panel.getByRole('listitem').first().getByRole('button').first().click();
      await panel.getByRole('button', { name: /\d/ }).last().click();
      await expect(panel.getByRole('alert')).toBeVisible({ timeout: 15_000 });
      await judge(page, 'checksum', theme, lang);
    });
  }
}

// --- the wizard ------------------------------------------------------------------------------------

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();

/** Where the wizard stands, from its one current step. */
function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

/** The wizard's model step (the fourth) on a machine with nothing: the engine is installed on the way. */
async function modelStep(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}#/wizard`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: Dispatched) => Promise<string> };
    const sentActions: Dispatched[] = [];
    const original = api.dispatch.bind(api);
    Reflect.set(window, 'ibSent', sentActions);
    api.dispatch = (action) => {
      sentActions.push(structuredClone(action));
      return original(action);
    };
  });
  await chooseManually(page);
  await expect(page.getByRole('radio').first()).toBeVisible();
  // The library recommends an engine that is adopted for the fixture machine; these runs install llama.cpp.
  await page.locator('[role="radio"][value="llama-cpp"]').click();
  await expect(primary(page)).toBeEnabled();
  await primary(page).click();
  await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(4);
  await expect(page.getByRole('main').getByRole('list').first()).toBeVisible();
}

test.describe('the wizard', () => {
  test('a_suggestion_that_is_not_on_this_pc_starts_its_download_there', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await modelStep(page, 'scenario=empty&lang=en&hf=fast');
    // The slot sits beside "Choose a file", and nothing was asked of the hub.
    await expect(page.getByRole('button', { name: 'Search Hugging Face' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Choose a file' })).toBeVisible();
    expect(await sentOf(page, 'search_models')).toEqual([]);
    await expect(primary(page)).toBeDisabled();

    // A suggestion that is not here asks for its own repository and opens on its own file.
    await page.getByRole('button', { name: 'Find on Hugging Face: Aster 35B-A3B' }).click();
    const panel = page.locator('#wizard-hf-panel');
    await expect(panel.getByRole('heading', { level: 3, name: 'Aster-35B-A3B-GGUF' })).toBeVisible();
    expect(await sentOf(page, 'search_models')).toEqual([{ action: 'search_models', query: ASTER }]);
    await expect(panel.getByRole('radio', { checked: true })).toContainText('Q4_K_XL');
    await expect(panel.getByRole('region', { name: 'Licence' })).toContainText('apache-2.0');
    await panel.getByRole('button', { name: /^Download 21\.4/ }).click();
    await expect(panel.getByText('Downloaded and checked')).toBeVisible({ timeout: 15_000 });
    await expect(panel.getByText('aster-35b-a3b is added to your models.')).toBeVisible();
    // The model is on the list and taken: the step can go on.
    await expect(primary(page)).toBeEnabled();
    expect(await sentOf(page, 'register_model')).toEqual([]);
    expect(await sentOf(page, 'download_model')).toHaveLength(1);
    expect((await sentOf(page, 'download_model'))[0]).toMatchObject({ repo: ASTER, add: { key: 'aster-35b-a3b' } });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('the search opens beside Choose a file and works on its own', async ({ page }) => {
    await modelStep(page, 'scenario=empty&lang=en&hf=fast');
    await page.getByRole('button', { name: 'Search Hugging Face' }).click();
    const panel = page.locator('#wizard-hf-panel');
    await expect(panel.getByText('This contacts huggingface.co.')).toBeVisible();
    await search(panel, 'borealis');
    await expect(results(panel)).toBeVisible();
    await page.getByRole('button', { name: 'Close the search' }).click();
    await expect(panel).toBeHidden();
    // "Choose a file" still works the way it did.
    await page.getByRole('button', { name: 'Choose a file' }).click();
    await expect(primary(page)).toBeEnabled();
  });

  for (const theme of THEMES) {
    for (const lang of LANGS) {
      test(`the model step with the search open in ${theme} and ${lang}: fits at 1440 x 900 and 800 x 520, clean`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await modelStep(page, `scenario=empty&lang=${lang}&hf=hold`, theme);
        await page.evaluate(() => {
          for (const element of document.querySelectorAll('main *')) element.scrollTop = 0;
        });
        await judgeWizard(page, 'collapsed', theme, lang);
        await page.getByRole('main').locator('article button[aria-label]').first().click();
        const panel = page.locator('#wizard-hf-panel');
        await expect(panel.getByRole('radio').first()).toBeVisible();
        await judgeWizard(page, 'detail', theme, lang);
        await panel.getByRole('button', { name: /\d/ }).last().click();
        await expect.poll(() => panel.getByRole('progressbar').getAttribute('aria-valuenow')).toBe('40');
        await judgeWizard(page, 'running', theme, lang);
        expect(seen.problems).toEqual([]);
        expect(seen.foreign).toEqual([]);
      });
    }
  }
});

/** A step of the wizard judged the way the wizard spec does: from where the page stands, no overflow, axe clean. */
async function judgeWizard(page: Page, name: string, theme: Theme, lang: Lang): Promise<void> {
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page), name).toEqual([]);
  await page.screenshot({ path: shotPath('huggingface', 'huggingface-wizard', `${name}-${theme}-${lang}`) });
  const size = page.viewportSize();
  await page.setViewportSize({ width: 800, height: 520 });
  await settled(page);
  expect(await overflow(page), `${name} small`).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('huggingface', 'huggingface-wizard', `${name}-${theme}-${lang}-small`) });
  if (size !== null) await page.setViewportSize(size);
  await settled(page);
}
