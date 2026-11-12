import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Settings → General → Export the model list (the last row): the row says what the portable catalog holds and leaves
// out, the button asks for a folder and names the file itself, the written path is shown, a cancelled picker
// and a refusal are told as they are. Fixture mode only; screenshots go to target/desktop-shots/settings-export/.

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens Settings in the fixture. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/settings`);
  await ready(page);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
  await row(page).scrollIntoViewIfNeeded();
}

const row = (page: Page): Locator => page.locator('[data-setting="general-export"]');

const WORDS = {
  en: {
    title: 'Export the model list',
    hint: 'Writes the portable catalog (the format of inference-brain.models.toml) as a new file in a folder you choose: the models, engines and presets with their settings. Paths on this PC are cut down to file or folder names or left out; remote model references, environment values and arguments that name a key, token or password are not included.',
    action: 'Export…',
    saved: 'Saved to',
    pick: 'Choose a folder for the model list',
    failed: 'The export failed: ',
  },
  de: {
    title: 'Modellliste exportieren',
    hint: 'Schreibt den portablen Katalog (das Format von inference-brain.models.toml) als neue Datei in einen gewählten Ordner: die Modelle, Engines und Voreinstellungen mit ihren Einstellungen. Pfade auf diesem PC werden auf Datei- oder Ordnernamen gekürzt oder weggelassen; Verweise auf entfernte Modelle, Umgebungswerte und Argumente, die einen Schlüssel, ein Token oder ein Passwort nennen, sind nicht enthalten.',
    action: 'Exportieren…',
    saved: 'Gespeichert unter',
    pick: 'Ordner für die Modellliste wählen',
    failed: 'Der Export ist fehlgeschlagen: ',
  },
} as const;

const PATH = /^~\/Documents\/inference-brain-models-\d{8}-\d{6}\.toml$/;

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

const sentActions = (page: Page): Promise<{ action: string; destination?: string }[]> =>
  page.evaluate(() => [...(Reflect.get(window, 'ibSent') as { action: string }[])]);

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`the row says what the export holds, and exporting writes a new file in the chosen folder (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`);
    await recordActions(page);

    await expect(row(page)).toContainText(words.title);
    await expect(row(page)).toContainText(words.hint);
    await expect(row(page).getByRole('status')).toHaveCount(0);
    expect(await sentActions(page)).toEqual([]);

    await row(page).getByRole('button', { name: words.action, exact: true }).click();

    const written = row(page).getByRole('status');
    await expect(written).toBeVisible();
    await expect(written).toContainText(words.saved);
    await expect(written.locator('code, [data-copy-value], span').filter({ hasText: PATH }).first()).toBeVisible();
    const sent = await sentActions(page);
    expect(sent).toHaveLength(1);
    expect(sent[0]?.action).toBe('export_catalog');
    expect(sent[0]?.destination).toMatch(PATH);
    expect(await calls(page)).toContain(`shell.pickFolder ${words.pick}`);

    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    // the scroll area only (scrollIntoView would move the window's frame too)
    await row(page).evaluate((element) => {
      const main = document.getElementById('main');
      if (main !== null) main.scrollTop += element.getBoundingClientRect().top - main.getBoundingClientRect().top - 120;
    });
    await page.screenshot({ path: shotPath('settings-export', 'written', `dark-${lang}`) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('a cancelled folder dialog writes nothing and says nothing', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await recordActions(page);
  await page.evaluate(() => {
    (Reflect.get(window, 'ibFixture') as { answerFolder: (path: string | null) => void }).answerFolder(null);
  });

  await row(page).getByRole('button', { name: WORDS.en.action, exact: true }).click();

  await expect(row(page).getByRole('button', { name: WORDS.en.action, exact: true })).toBeEnabled();
  expect(await calls(page)).toContain(`shell.pickFolder ${WORDS.en.pick}`);
  expect(await sentActions(page)).toEqual([]);
  await expect(row(page).getByRole('status')).toHaveCount(0);
  await expect(row(page).getByRole('alert')).toHaveCount(0);
});

test('a refused export is said in the daemon\'s words, and the button can be pressed again', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await refuseNext(page, 'export destination ~/Documents/x.toml already exists', 'job');

  await row(page).getByRole('button', { name: WORDS.en.action, exact: true }).click();

  await expect(row(page)).toContainText(`${WORDS.en.failed}export destination ~/Documents/x.toml already exists`);
  await expect(row(page).getByRole('status')).toHaveCount(0);
  await expect(row(page).getByRole('button', { name: WORDS.en.action, exact: true })).toBeEnabled();

  // the second try goes through and takes the error away
  await row(page).getByRole('button', { name: WORDS.en.action, exact: true }).click();
  await expect(row(page).getByRole('status')).toBeVisible();
  await expect(row(page)).not.toContainText(WORDS.en.failed);
});

test('a refusal of the call itself is said the same way', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de');
  await refuseNext(page, 'Der Hintergrunddienst darf das nicht.', 'rejection');

  await row(page).getByRole('button', { name: WORDS.de.action, exact: true }).click();

  await expect(row(page)).toContainText(`${WORDS.de.failed}Der Hintergrunddienst darf das nicht.`);
});
