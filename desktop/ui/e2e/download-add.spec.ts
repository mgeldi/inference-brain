import { expect, test, type Locator, type Page } from '@playwright/test';

import { chooseManually, ready, watch } from './helpers.ts';

// A Hugging Face download asks the library to add its row (`add` of `download_model`), so a
// download that ends while no panel is open still leaves a model, and a row the library could not
// write leaves the file and the person's own "Add it again". The fixture plays the library's end of
// a download (`fixtureHuggingFace.ts`): `?hf=fast` ends it in about a second, `?hfadd=refused` is a
// catalog that moved while the bytes came down. No spec reaches the network.

const BOREALIS = 'acme-labs/borealis-27b-it-GGUF';

interface Dispatched {
  readonly action: string;
  readonly [key: string]: unknown;
}

/** Opens the Models page, "Add a model", its Hugging Face tab, and records what the page sends. */
async function openHub(page: Page, query: string): Promise<Locator> {
  await page.goto(`/?${query}#/models`);
  await ready(page);
  await page.evaluate(() => {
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
  await expect(panel.getByRole('search')).toBeVisible();
  return panel;
}

async function sentOf(page: Page, action: string): Promise<Dispatched[]> {
  const all = await page.evaluate(() => [...(Reflect.get(window, 'ibSent') as Dispatched[])]);
  return all.filter((entry) => entry.action === action);
}

/** Searches for borealis, opens its repository and chooses the Q4_K_M version. */
async function chooseBorealis(panel: Locator): Promise<void> {
  const box = panel.getByRole('searchbox');
  await box.fill('borealis');
  await box.press('Enter');
  await panel.getByRole('region', { name: 'Search results' }).getByRole('button', { name: 'borealis-27b-it-GGUF', exact: true }).click();
  await panel.getByRole('radio', { name: /Q4_K_M/ }).click();
}

const download = (panel: Locator): Locator => panel.getByRole('button', { name: /^Download( |$)/ });

/** The notifications (toasts) the window shows; an open sheet hides them from the accessibility tree, and they are still drawn. */
const notices = (page: Page): Locator =>
  page.getByRole('region', { name: /Notifications|Benachrichtigungen/, includeHidden: true }).getByRole('listitem', { includeHidden: true });

const models = (page: Page): Promise<string[]> =>
  page.evaluate(() =>
    (Reflect.get(window, 'ibFixture') as { productSnapshot(): Promise<{ catalog: { models: { key: string }[] } }> })
      .productSnapshot()
      .then((snapshot) => snapshot.catalog.models.map((model) => model.key)),
  );

test.describe('a download that adds its row', () => {
  test('a_row_refused_while_no_panel_is_open_is_told_once_as_a_notification', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast&hfadd=refused');
    await chooseBorealis(panel);
    await download(panel).click();
    await expect(panel.getByRole('progressbar', { name: 'Download progress' })).toBeVisible();
    // The sheet closes while the bytes come down: no panel follows the job when it ends.
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    const notice = notices(page).filter({ hasText: 'A downloaded model was not added' });
    await expect(notice).toHaveCount(1, { timeout: 15_000 });
    await expect(notice).toContainText('borealis-27b.gguf is in your models folder');
    // The library's words can hold the catalog's path: the notification does not carry them.
    await expect(notice).not.toContainText('the daemon runs');
    await expect(notice).not.toContainText('.toml');
    expect(await models(page)).not.toContain('borealis-27b-2');
    // The shell sends the product again every second or so; the core told the job once.
    await page.waitForTimeout(2_500);
    await expect(notices(page).filter({ hasText: 'A downloaded model was not added' })).toHaveCount(1);
  });

  test('ends_with_the_model_on_the_list_although_the_panel_was_closed_on_the_way', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast');
    await chooseBorealis(panel);
    await download(panel).click();
    await expect(panel.getByRole('progressbar', { name: 'Download progress' })).toBeVisible();
    // The sheet closes while the bytes come down: no panel is mounted when the job ends.
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    await expect.poll(() => models(page), { timeout: 15_000 }).toContain('borealis-27b-2');
    await expect(page.getByRole('main').getByRole('heading', { level: 3, name: 'borealis-27b' })).toBeVisible();
    // The window sent the row with the download, and nothing of its own: the library wrote it.
    expect(await sentOf(page, 'register_model')).toEqual([]);
    expect(await sentOf(page, 'download_model')).toHaveLength(1);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('a_row_the_library_could_not_write_leaves_the_file_and_offers_to_add_it_again', async ({ page }) => {
    const panel = await openHub(page, 'scenario=ready&lang=en&hf=fast&hfadd=refused');
    await chooseBorealis(panel);
    await download(panel).click();

    const alert = panel.getByRole('alert');
    await expect(alert).toContainText('The file is in your models folder, but it was not added to your models', { timeout: 15_000 });
    await expect(alert).toContainText('the daemon runs');
    // The panel is open and says it in place: the window does not say it a second time. A toast
    // enters with a transition, so the absence is read after it would have been drawn.
    await page.waitForTimeout(1_000);
    await expect(notices(page)).toHaveCount(0);
    // The catalog was not written, and the panel did not write it on its own.
    expect(await models(page)).not.toContain('borealis-27b-2');
    expect(await sentOf(page, 'register_model')).toEqual([]);

    // Every installed engine that reads the file is a way on. The person adds it: that is the one
    // `register_model`, for the engine they named, and then it is on the list.
    await expect(panel.getByRole('button', { name: /^Add with / }).first()).toHaveText('Add with llama.cpp');
    await panel.getByRole('button', { name: 'Add with PolyStrata' }).click();
    await expect(panel.getByText('borealis-27b is added to your models.')).toBeVisible();
    const registered = await sentOf(page, 'register_model');
    expect(registered).toHaveLength(1);
    expect(registered[0]).toMatchObject({
      draft: { key: 'borealis-27b-2', backend: 'polystrata', model_ref: BOREALIS, artifact: '~/.local/share/inference-brain/models/acme-labs/borealis-27b-it-GGUF/borealis-27b.gguf' },
    });
    expect(await models(page)).toContain('borealis-27b-2');
  });
});

// --- the suggestions of the wizard, from the recipe data ---------------------------------------------

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();

/** The wizard's model step (the fourth) on a machine with nothing: the engine is installed on the way. */
async function modelStep(page: Page, query: string): Promise<void> {
  await page.goto(`/?${query}#/wizard`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await chooseManually(page);
  await expect(page.getByRole('radio').first()).toBeVisible();
  // The library recommends an engine that is adopted for the fixture machine; these runs install llama.cpp.
  await page.locator('[role="radio"][value="llama-cpp"]').click();
  await expect(primary(page)).toBeEnabled();
  await primary(page).click();
  await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(4);
  await expect(page.getByRole('main').getByRole('list').first()).toBeVisible();
}

/** Where the wizard stands, from its one current step. */
function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

/** The card of the suggestion named `name`: the list item that holds its name. */
const card = (page: Page, name: string): Locator => page.getByRole('main').getByRole('listitem').filter({ hasText: name }).first();

test.describe('the suggestions of the wizard', () => {
  test('state_what_the_recipe_data_states_in_the_language_of_the_window', async ({ page }) => {
    await modelStep(page, 'scenario=empty&lang=en&hf=fast');
    const aster = card(page, 'Aster 35B-A3B');
    await expect(aster).toContainText('A good all-rounder');
    await expect(aster).toContainText('21.4 GB');
    await expect(aster).toContainText('one 32 GB graphics card and 64 GB of system memory');
  });

  test('speak_German_where_the_recipe_has_German_words_and_number_the_machine_in_German', async ({ page }) => {
    await modelStep(page, 'scenario=empty&lang=de&hf=fast');
    const aster = card(page, 'Aster 35B-A3B');
    await expect(aster).toContainText('Ein guter Allrounder');
    await expect(aster).not.toContainText('A good all-rounder');
    await expect(aster).toContainText('21,4 GB');
    await expect(aster).toContainText('eine Grafikkarte mit 32 GB und 64 GB Arbeitsspeicher');
    await expect(aster).not.toContainText('GiB of system memory');
  });
});
