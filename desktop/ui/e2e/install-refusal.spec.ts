import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, chooseManually, ready, refuseNext, watch } from './helpers.ts';

// "Install and continue" refused: the toast says it in plain words, never as a raw `{words}`, an
// identical toast replaces the one on screen, and a second press while the first is in flight does
// nothing (R2-3). The wizard's primary button and the Engines install dialog are both covered.

/** The shell's own sentence for a catalog it will not write: names a socket and a path, and is not what a person is shown. */
const SHELL_WORDS =
  'the daemon on /run/user/1000/example/control.sock was already running when this window opened, and it does not say which catalog it runs';

/** The words of each refusal the shell can name (kind of its error), by language. */
const PLAIN = {
  catalog_foreign: {
    en: { title: 'llama.cpp could not be installed', body: 'Nothing was changed. The background service that is running was not started by this app, so its catalog cannot be changed from here. Quit that service and open Inference Brain again to get one of its own.' },
    de: { title: 'llama.cpp ließ sich nicht installieren', body: 'Es wurde nichts geändert. Der laufende Hintergrunddienst wurde nicht von dieser App gestartet, deshalb kann sie seinen Katalog nicht bearbeiten. Den Hintergrunddienst beenden und Inference Brain erneut öffnen; die App startet dann ihren eigenen.' },
  },
  catalog_file: {
    en: { title: 'llama.cpp could not be installed', body: 'Nothing was changed. The catalog file cannot be changed by your user account. Details are in the logs.' },
    de: { title: 'llama.cpp ließ sich nicht installieren', body: 'Es wurde nichts geändert. Die Katalogdatei ist für dieses Benutzerkonto nicht beschreibbar. Details stehen in den Logs.' },
  },
  daemon_silent: {
    en: { title: 'llama.cpp could not be installed', body: 'Nothing was changed. The background service this window was attached to no longer answers. Start it again, then retry.' },
    de: { title: 'llama.cpp ließ sich nicht installieren', body: 'Es wurde nichts geändert. Der Hintergrunddienst, mit dem dieses Fenster verbunden war, antwortet nicht mehr. Den Hintergrunddienst erneut starten und dann noch einmal versuchen.' },
  },
} as const;

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const dialog = (page: Page): Locator => page.getByRole('dialog');

function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

/** Opens the wizard on its engine step, with the tested version of llama.cpp looked up. */
async function engineStep(page: Page, lang: 'en' | 'de'): Promise<void> {
  await page.goto(`/?scenario=empty&lang=${lang}#/wizard`);
  await ready(page);
  // The wizard's code loads when the route opens: step 0 is "not there yet", and the window opens on step 2.
  await expect.poll(() => stepNumber(page)).toBeGreaterThan(0);
  while ((await stepNumber(page)) < 2) {
    await primary(page).click();
    await page.waitForTimeout(50);
  }
  // The recommendation, then "Choose manually": the engine step is the third.
  await chooseManually(page);
  await expect.poll(() => stepNumber(page)).toBe(3);
  // The library recommends an engine that is adopted for the fixture machine: these runs install llama.cpp.
  await page.locator('[role="radio"][value="llama-cpp"]').click();
  await expect(primary(page)).toBeEnabled();
}

const installs = async (page: Page): Promise<number> => (await calls(page)).filter((call) => call === 'dispatch install_runtime').length;

for (const lang of ['en', 'de'] as const) {
  test.describe(`the wizard's install is refused in ${lang}`, () => {
    test('says it plainly, once, and a second refusal in the same words replaces the toast', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await engineStep(page, lang);
      const plain = PLAIN.catalog_foreign[lang];

      await refuseNext(page, SHELL_WORDS, 'rejection', 'catalog_foreign');
      await primary(page).click();
      await expect(toasts(page)).toContainText(plain.title);
      await expect(toasts(page)).toContainText(plain.body);
      expect(await toasts(page).innerText()).not.toMatch(/[{}]|\/run\/user|control\.sock/);

      // The button is free again, and a second press is refused in the same words: one toast, not two.
      await expect(primary(page)).toBeEnabled();
      await refuseNext(page, SHELL_WORDS, 'rejection', 'catalog_foreign');
      await primary(page).click();
      await expect.poll(() => installs(page)).toBe(2);
      await expect(toasts(page).getByText(plain.title)).toHaveCount(1);
      await expect(toasts(page).getByText(plain.body)).toHaveCount(1);
      expect(await stepNumber(page)).toBe(3);
      expect(seen.problems).toEqual([]);
    });

    for (const word of ['catalog_file', 'daemon_silent'] as const) {
      test(`words the refusal ${word} in its own sentence`, async ({ page, baseURL }) => {
        const seen = await watch(page, baseURL ?? '');
        await engineStep(page, lang);
        const plain = PLAIN[word][lang];

        await refuseNext(page, SHELL_WORDS, 'rejection', word);
        await primary(page).click();

        await expect(toasts(page)).toContainText(plain.title);
        await expect(toasts(page)).toContainText(plain.body);
        expect(await toasts(page).innerText()).not.toMatch(/[{}]|\/run\/user|control\.sock/);
        expect(seen.problems).toEqual([]);
      });
    }
  });
}

test.describe('what a refusal without a word of its own shows', () => {
  test('a refusal the shell did not classify keeps its own words, in the body', async ({ page }) => {
    await engineStep(page, 'en');
    await refuseNext(page, 'The disk is full.', 'rejection');
    await primary(page).click();
    await expect(toasts(page)).toContainText('llama.cpp could not be installed');
    await expect(toasts(page)).toContainText('The disk is full.');
  });

  test('a refusal with no words shows no body at all, not an empty line and not a raw placeholder', async ({ page }) => {
    await engineStep(page, 'en');
    await refuseNext(page, '', 'rejection');
    await primary(page).click();
    await expect(toasts(page)).toContainText('llama.cpp could not be installed');
    // the title and nothing under it
    expect((await toasts(page).innerText()).trim()).toBe('llama.cpp could not be installed');
  });
});

test.describe('a second press while the first is in flight does nothing', () => {
  test('two presses of the wizard button in one turn of the event loop start one install', async ({ page }) => {
    await engineStep(page, 'en');

    // No render between the two clicks: only a guard that does not wait for React state holds the second.
    await primary(page).evaluate((button: HTMLElement) => {
      button.click();
      button.click();
    });

    await expect.poll(() => stepNumber(page), { timeout: 15_000 }).toBe(4);
    expect(await installs(page)).toBe(1);
  });

  test('two presses of the install dialog of Engines start one install', async ({ page }) => {
    await page.goto('/?scenario=ready&lang=en#/engines');
    await ready(page);
    await page.locator('[data-row="missing:vllm"]').getByRole('button', { name: 'Install', exact: true }).click();
    await expect(dialog(page)).toContainText('Install vLLM 0.29.0');
    const confirm = dialog(page).getByRole('button', { name: 'Install', exact: true });
    await expect(confirm).toBeEnabled();

    await confirm.evaluate((button: HTMLElement) => {
      button.click();
      button.click();
    });

    await expect(toasts(page)).toContainText('vLLM 0.29.0 is installed', { timeout: 10_000 });
    expect(await installs(page)).toBe(1);
    await expect(toasts(page).getByText('vLLM 0.29.0 is installed')).toHaveCount(1);
  });

  test('an install refused on the Engines screen says it plainly there too', async ({ page }) => {
    await page.goto('/?scenario=ready&lang=en#/engines');
    await ready(page);
    await page.locator('[data-row="missing:vllm"]').getByRole('button', { name: 'Install', exact: true }).click();
    await refuseNext(page, SHELL_WORDS, 'rejection', 'catalog_foreign');
    await dialog(page).getByRole('button', { name: 'Install', exact: true }).click();

    await expect(toasts(page)).toContainText('vLLM could not be installed');
    await expect(toasts(page)).toContainText(PLAIN.catalog_foreign.en.body);
    expect(await toasts(page).innerText()).not.toMatch(/[{}]|control\.sock/);
  });
});
