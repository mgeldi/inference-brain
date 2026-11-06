import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Settings → Connection → Stop the service: the row (words in both languages), the confirmation dialog, the
// action it sends, a refusal staying inside the dialog, and the result: the start page with its view of a
// service that does not answer, where it can be started again. Fixture mode only; screenshots go to
// target/desktop-shots/settings-stop-service/.

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens Settings in the fixture. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/settings`);
  await ready(page);
  await expect(page.locator('[data-setting="general-language"]')).toBeVisible();
  await row(page).scrollIntoViewIfNeeded();
}

const row = (page: Page): Locator => page.locator('[data-setting="connection-stop"]');
const dialog = (page: Page): Locator => page.getByRole('dialog');

const WORDS = {
  en: {
    title: 'Stop the service',
    hint: 'Stops the background service and every model it runs. The window stays open; start it again from here or by opening the app.',
    stop: 'Stop',
    dialogTitle: 'Stop the service?',
    confirm: 'Stop the service',
    cancel: 'Cancel',
    gone: 'The background service is stopped',
    again: 'Start again',
    toast: 'The background service was stopped',
    notRunning: 'The service is not running.',
  },
  de: {
    title: 'Dienst beenden',
    hint: 'Beendet den Hintergrunddienst und alle Modelle, die er ausführt. Das Fenster bleibt offen; neu starten lässt er sich hier oder beim nächsten Öffnen der App.',
    stop: 'Beenden',
    dialogTitle: 'Dienst beenden?',
    confirm: 'Dienst beenden',
    cancel: 'Abbrechen',
    gone: 'Der Hintergrunddienst ist gestoppt',
    again: 'Erneut starten',
    toast: 'Der Hintergrunddienst wurde gestoppt',
    notRunning: 'Der Dienst läuft nicht.',
  },
} as const;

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

const sentActions = (page: Page): Promise<unknown[]> => page.evaluate(() => [...(Reflect.get(window, 'ibSent') as unknown[])]);

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`in ${lang}`, () => {
    test('the row says what stopping does and offers a danger button, and pressing it only asks', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=ready&lang=${lang}`);
      await recordActions(page);

      await expect(row(page)).toContainText(words.title);
      await expect(row(page)).toContainText(words.hint);
      const button = row(page).getByRole('button', { name: words.stop, exact: true });
      await expect(button).toBeEnabled();
      await expect(button).toHaveAccessibleDescription(words.hint);
      await settled(page);
      await page.screenshot({ path: shotPath('settings-stop-service', 'row', `dark-${lang}`) });

      await button.click();

      await expect(dialog(page)).toBeVisible();
      await expect(dialog(page).getByRole('heading', { name: words.dialogTitle })).toBeVisible();
      await expect(dialog(page).getByRole('button', { name: words.confirm, exact: true })).toBeVisible();
      await expect(dialog(page).getByRole('button', { name: words.cancel, exact: true })).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: shotPath('settings-stop-service', 'dialog', `dark-${lang}`) });
      expect(await sentActions(page)).toEqual([]);

      // Cancel changes nothing and gives the focus back to the button.
      await dialog(page).getByRole('button', { name: words.cancel, exact: true }).click();
      await expect(dialog(page)).toHaveCount(0);
      await expect(button).toBeFocused();
      expect(await sentActions(page)).toEqual([]);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('confirming stops the service and the window shows the stopped service, with the way to start it again', async ({ page }) => {
      await open(page, `scenario=ready&lang=${lang}`);
      await recordActions(page);
      await row(page).getByRole('button', { name: words.stop, exact: true }).click();

      await dialog(page).getByRole('button', { name: words.confirm, exact: true }).click();

      expect(await sentActions(page)).toEqual([{ action: 'control', command: { action: 'shutdown' } }]);
      await expect(dialog(page)).toHaveCount(0);
      await expect(page).toHaveURL(/#\/$/);
      await expect(page.getByRole('main').getByText(words.gone)).toBeVisible();
      await expect(page.getByRole('main').getByRole('button', { name: words.again })).toBeVisible();
      await expect(page.getByRole('region', { name: /Notifications|Benachrichtigungen/ })).toContainText(words.toast);
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('settings-stop-service', 'stopped', `dark-${lang}`) });
    });
  });
}

test('the stopped service is started again from the start page', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await row(page).getByRole('button', { name: WORDS.en.stop, exact: true }).click();
  await dialog(page).getByRole('button', { name: WORDS.en.confirm, exact: true }).click();
  await expect(page.getByRole('main').getByText(WORDS.en.gone)).toBeVisible();

  await page.getByRole('main').getByRole('button', { name: WORDS.en.again }).click();

  await expect(page.getByRole('main').getByText(WORDS.en.gone)).toHaveCount(0);
  expect(await calls(page)).toContain('daemon.start');
});

test('a refusal is said inside the dialog, which stays open, and nothing else happens', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await refuseNext(page, 'this window was opened to attach only', 'job');
  await row(page).getByRole('button', { name: WORDS.en.stop, exact: true }).click();

  await dialog(page).getByRole('button', { name: WORDS.en.confirm, exact: true }).click();

  await expect(dialog(page)).toContainText('The service was not stopped: this window was opened to attach only');
  await expect(page).toHaveURL(/#\/settings/);
  await expect(dialog(page).getByRole('button', { name: WORDS.en.confirm, exact: true })).toBeEnabled();
  await page.screenshot({ path: shotPath('settings-stop-service', 'refused', 'dark-en') });

  // the second try goes through
  await dialog(page).getByRole('button', { name: WORDS.en.confirm, exact: true }).click();
  await expect(page.getByRole('main').getByText(WORDS.en.gone)).toBeVisible();
});

test('a service that is not running cannot be stopped again', async ({ page }) => {
  await open(page, 'scenario=daemon-gone&lang=en');

  await expect(row(page).getByRole('button', { name: WORDS.en.stop, exact: true })).toBeDisabled();
  await expect(row(page)).toContainText(WORDS.en.notRunning);
});
