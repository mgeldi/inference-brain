import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Settings → General → the three defaults: the default model, the fallback model and the models folder.
// Each row says what the setting means, shows what the catalog holds, writes it through save_settings
// and tells a refusal in the daemon's words. Fixture mode only; screenshots go to
// target/desktop-shots/settings-defaults/.

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens Settings in the fixture. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/settings`);
  await ready(page);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
}

const row = (page: Page, id: 'default-model' | 'fallback-model' | 'models-folder'): Locator => page.locator(`[data-setting="general-${id}"]`);

/** Scrolls the page's own scroll area so that the default model row is near the top. */
async function showRows(page: Page): Promise<void> {
  await row(page, 'default-model').evaluate((element) => {
    const main = document.getElementById('main');
    if (main !== null) main.scrollTop += element.getBoundingClientRect().top - main.getBoundingClientRect().top - 200;
  });
}

/** Every action the page sends from now on, in order, with its payload (the fixture only records the names). */
async function recordActions(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return dispatch(action);
    };
  });
}

const sentActions = (page: Page): Promise<Record<string, unknown>[]> => page.evaluate(() => [...(Reflect.get(window, 'ibSent') as Record<string, unknown>[])]);

const WORDS = {
  en: {
    defaultModel: 'Default model',
    defaultHint:
      'Loads when no model has been chosen yet. The command “ib start” uses it too.',
    fallback: 'Fallback model',
    fallbackHint: 'Loads when a model is stopped or a start fails.',
    none: 'None',
    folder: 'Models folder',
    folderHint: 'Model files listed without a full path are looked up in this folder. A model whose file is not in the new folder shows as “Not on this PC”.',
    change: 'Change…',
    open: 'Open',
    pick: 'Choose the models folder',
    restart: 'Restart needed',
    saveFailed: 'This could not be saved.',
  },
  de: {
    defaultModel: 'Standardmodell',
    defaultHint:
      'Lädt, wenn noch kein Modell gewählt wurde. Gilt auch für den Befehl „ib start“.',
    fallback: 'Ersatzmodell',
    fallbackHint: 'Lädt, wenn ein Modell gestoppt wird oder ein Start fehlschlägt.',
    none: 'Keins',
    folder: 'Modellordner',
    folderHint: 'Modelldateien ohne vollständigen Pfad werden in diesem Ordner gesucht. Ein Modell, dessen Datei nicht im neuen Ordner liegt, erscheint als „Nicht auf diesem PC“.',
    change: 'Ändern…',
    open: 'Öffnen',
    pick: 'Modellordner wählen',
    restart: 'Neustart nötig',
    saveFailed: 'Das ließ sich nicht speichern.',
  },
} as const;

const MODELS = ['Aster 35B-A3B', 'Borealis 27B', 'Cinder 27B', 'Dune Scout 17B-16E', 'Ember Flash', 'Fjord 120B', 'Gale Code 24B', 'Halo E4B', 'Swift 1.5 IQ3_S'];

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`the three rows stand between "load the last model" and the export, with their words and values (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`);

    const ids = await page.locator('[data-setting^="general-"]').evaluateAll((rows) => rows.map((element) => element.getAttribute('data-setting')));
    // The look of the window is its own section now (Appearance), so General holds the language, the
    // login entry, the load-last-model switch, the three defaults, the export and the app's own updates.
    expect(ids).toEqual(['general-language', 'general-autostart', 'general-load-last', 'general-default-model', 'general-fallback-model', 'general-models-folder', 'general-export', 'general-version', 'general-updates']);

    await expect(row(page, 'default-model')).toContainText(words.defaultModel);
    await expect(row(page, 'default-model')).toContainText(words.defaultHint);
    await expect(row(page, 'default-model').getByRole('combobox', { name: words.defaultModel })).toContainText('Swift 1.5 IQ3_S');
    await expect(row(page, 'fallback-model')).toContainText(words.fallbackHint);
    await expect(row(page, 'fallback-model').getByRole('combobox', { name: words.fallback })).toContainText('Gale Code 24B');
    await expect(row(page, 'models-folder')).toContainText(words.folderHint);
    // F11: the row shows the folder the product resolves — the full path, not the bare word —
    // and opens it beside changing it.
    await expect(row(page, 'models-folder').locator('code')).toHaveText('~/.local/share/inference-brain/models');
    await expect(row(page, 'models-folder').locator('code')).toHaveAttribute('title', '~/.local/share/inference-brain/models');
    await expect(row(page, 'models-folder').getByRole('button', { name: words.open, exact: true })).toBeEnabled();
    await expect(row(page, 'models-folder').getByRole('button', { name: words.change, exact: true })).toBeEnabled();
    // the daemon takes the catalog up when it reloads it: no restart, no badge
    for (const id of ['default-model', 'fallback-model', 'models-folder'] as const) await expect(row(page, id)).not.toContainText(words.restart);

    await showRows(page);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('settings-defaults', 'rows', `dark-${lang}`) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test(`the fallback select offers "${words.none}" and every model by name, and choosing writes save_settings (${lang})`, async ({ page }) => {
    await open(page, `scenario=ready&lang=${lang}`);
    await recordActions(page);
    await showRows(page);

    await row(page, 'fallback-model').getByRole('combobox', { name: words.fallback }).click();
    await expect(page.getByRole('option')).toHaveText([words.none, ...MODELS]);
    await settled(page);
    await page.screenshot({ path: shotPath('settings-defaults', 'fallback-open', `dark-${lang}`) });

    await page.getByRole('option', { name: 'Halo E4B' }).click();

    await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText('Halo E4B');
    expect(await sentActions(page)).toEqual([{ action: 'save_settings', settings: { fallback_model: 'halo-e4b' } }]);
    await expect(row(page, 'fallback-model').getByRole('alert')).toHaveCount(0);
  });
}

test('the default model: a choice is written, shown, and stays after the snapshot has caught up', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await recordActions(page);
  await showRows(page);

  const select = row(page, 'default-model').getByRole('combobox', { name: WORDS.en.defaultModel });
  await select.click();
  await expect(page.getByRole('option')).toHaveText(MODELS);
  await page.getByRole('option', { name: 'Borealis 27B' }).click();

  await expect(select).toContainText('Borealis 27B');
  expect(await sentActions(page)).toEqual([{ action: 'save_settings', settings: { default_model: 'borealis-27b' } }]);
  // longer than the screen holds a chosen value for a snapshot that has not agreed (2 s)
  await page.waitForTimeout(2300);
  await expect(select).toContainText('Borealis 27B');
});

test('"None" takes the fallback out of the catalog, and the select then says None', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await recordActions(page);
  await showRows(page);

  await row(page, 'fallback-model').getByRole('combobox', { name: WORDS.en.fallback }).click();
  await page.getByRole('option', { name: WORDS.en.none, exact: true }).click();

  await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText(WORDS.en.none);
  expect(await sentActions(page)).toEqual([{ action: 'save_settings', settings: { fallback_model: null } }]);
  await page.waitForTimeout(2300);
  await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText(WORDS.en.none);
});

test('a fallback that was saved is the one the start page offers', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await row(page, 'fallback-model').getByRole('combobox', { name: WORDS.en.fallback }).click();
  await page.getByRole('option', { name: 'Halo E4B' }).click();
  await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText('Halo E4B');

  await page.evaluate(() => {
    window.location.hash = '#/';
  });
  await page.getByRole('button', { name: 'More actions' }).click();
  await expect(page.getByRole('menuitem', { name: 'Switch to the fallback model (Halo E4B)' })).toBeVisible();
});

test('the models folder: "Change…" asks for a folder and writes it, and a cancelled dialog writes nothing', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await recordActions(page);
  await showRows(page);
  const folder = row(page, 'models-folder');

  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as { answerFolder: (path: string | null) => void }).answerFolder(null);
  });
  await folder.getByRole('button', { name: WORDS.en.change, exact: true }).click();
  expect(await calls(page)).toContain(`shell.pickFolder ${WORDS.en.pick}`);
  expect(await sentActions(page)).toEqual([]);
  await expect(folder.locator('code')).toHaveText('~/.local/share/inference-brain/models');

  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as { answerFolder: (path: string | null) => void }).answerFolder('/data/weights');
  });
  await folder.getByRole('button', { name: WORDS.en.change, exact: true }).click();

  await expect(folder.locator('code')).toHaveText('/data/weights');
  expect(await sentActions(page)).toEqual([{ action: 'save_settings', settings: { model_dir: '/data/weights' } }]);
  await expect(folder).not.toContainText(WORDS.en.restart);
});

test('a refused write is said under its row in the daemon\'s words, and the select keeps the saved value', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await showRows(page);
  await refuseNext(page, 'unknown model: halo-e4b', 'job');

  await row(page, 'fallback-model').getByRole('combobox', { name: WORDS.en.fallback }).click();
  await page.getByRole('option', { name: 'Halo E4B' }).click();

  await expect(row(page, 'fallback-model')).toContainText('unknown model: halo-e4b');
  await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText('Gale Code 24B');
  // the next try goes through and takes the refusal away
  await row(page, 'fallback-model').getByRole('combobox', { name: WORDS.en.fallback }).click();
  await page.getByRole('option', { name: 'Halo E4B' }).click();
  await expect(row(page, 'fallback-model').getByRole('combobox')).toContainText('Halo E4B');
  await expect(row(page, 'fallback-model')).not.toContainText('unknown model');
});

test('a refused folder is said under the row and the old folder stays', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de');
  await showRows(page);
  await refuseNext(page, 'Der Hintergrunddienst darf das nicht.', 'rejection');

  await row(page, 'models-folder').getByRole('button', { name: WORDS.de.change, exact: true }).click();

  await expect(row(page, 'models-folder')).toContainText('Der Hintergrunddienst darf das nicht.');
  await expect(row(page, 'models-folder').locator('code')).toHaveText('~/.local/share/inference-brain/models');
});

test('Expert names the catalog key beside each label', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&mode=expert');

  await expect(row(page, 'default-model').locator('code')).toHaveText('default_model');
  await expect(row(page, 'fallback-model').locator('code').first()).toHaveText('fallback_model');
  await expect(row(page, 'models-folder').locator('code').first()).toHaveText('model_dir');
});

test('a catalog with no models disables the selects instead of offering nothing', async ({ page }) => {
  await open(page, 'scenario=empty&lang=en');
  await showRows(page);

  await expect(row(page, 'default-model').getByRole('combobox')).toBeDisabled();
  await expect(row(page, 'fallback-model').getByRole('combobox')).toBeDisabled();
});

// The key switch cannot be changed in the window: Simple mode says so in a sentence, Expert mode
// names the catalog key that sets it.
for (const lang of ['en', 'de'] as const) {
  test(`the key row words why it is fixed per mode (${lang})`, async ({ page }) => {
    await open(page, `scenario=ready&lang=${lang}&mode=simple`);
    const auth = page.locator('[data-setting="connection-auth"]');
    await expect(auth).toContainText(lang === 'en' ? 'Expert mode shows where it is set' : 'der Expertenmodus zeigt, wo');
    await expect(auth).not.toContainText('gateway_auth');
    await open(page, `scenario=ready&lang=${lang}&mode=expert`);
    await expect(page.locator('[data-setting="connection-auth"]')).toContainText('gateway_auth');
  });
}
