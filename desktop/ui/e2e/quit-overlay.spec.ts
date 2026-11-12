import { expect, test, type Page } from '@playwright/test';

import { push, ready, shellCall } from './helpers.ts';

// The "Stopping" state tells what is happening. A model's memory is saved only when the shell says
// the stop has one to save (a model runs on a backend that can save its state); the real shell
// reads that from the dashboard and the capability table, the fixture from "a model runs". Every
// other stop is a plain stop, and its force hint warns of no loss.

async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark`);
  await ready(page);
}

const dialog = (page: Page) => page.getByRole('dialog', { name: /Stopping Inference Brain|Inference Brain wird beendet/ });

test.describe('what the Stopping state says', () => {
  test('a stop with a model running says its memory is saved first, and warns about the loss', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await shellCall(page, 'quit');

    await expect(dialog(page)).toContainText('The model’s memory is saved first');
    await expect(dialog(page)).toContainText('Memory that is still being saved is lost.');
  });

  test('a stop with no model running is a plain stop and claims nothing', async ({ page }) => {
    await open(page, 'scenario=empty&lang=en');
    await shellCall(page, 'quit');

    await expect(dialog(page)).toContainText('The background service is shutting down.');
    await expect(dialog(page)).not.toContainText('memory');
    await expect(dialog(page)).toContainText('Ends everything now without waiting.');
  });

  test('a shell that does not say is a plain stop', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await push(page, { kind: 'quit-progress', elapsedS: 3 });

    await expect(dialog(page)).toContainText('The background service is shutting down.');
    await expect(dialog(page)).toContainText('Stopping for 3 s');
  });

  test('the shell saying it saves turns the plain words into the saving ones, in German too', async ({ page }) => {
    await open(page, 'scenario=empty&lang=de');
    await push(page, { kind: 'quit-progress', elapsedS: 2, savesState: false });
    await expect(dialog(page)).toContainText('Der Hintergrunddienst wird heruntergefahren.');
    await expect(dialog(page)).not.toContainText('Gedächtnis');

    await push(page, { kind: 'quit-progress', elapsedS: 3, savesState: true });
    await expect(dialog(page)).toContainText('Zuerst wird das Gedächtnis des Modells gesichert');
  });
});

test.describe('a Quit while a setup runs asks first (WIN-124)', () => {
  const ask = (page: Page) => page.getByRole('dialog', { name: /A setup is still running|Eine Einrichtung läuft noch/ });

  test('the tray asks in the window, names what has come, and "Keep setting up" quits nothing', async ({ page }) => {
    await open(page, 'scenario=ready&lang=de');
    await push(page, { kind: 'quit-ask', label: 'Swift 1.5 IQ3_S', downloadedBytes: 10 * 1024 ** 3, totalBytes: 78 * 1024 ** 3 });
    await expect(ask(page)).toContainText('Swift 1.5 IQ3_S wird eingerichtet: bisher 10');
    await expect(ask(page)).toContainText('Vollständige Dateien bleiben im Modellordner');
    await ask(page).getByRole('button', { name: 'Weiter einrichten' }).click();
    await expect(ask(page)).toBeHidden();
    await expect(dialog(page)).toBeHidden();
  });

  test('"Quit anyway" is the ordinary Quit', async ({ page }) => {
    await open(page, 'scenario=ready&lang=en');
    await push(page, { kind: 'quit-ask', label: 'Swift 1.5 IQ3_S', downloadedBytes: 0, totalBytes: null });
    await ask(page).getByRole('button', { name: 'Quit anyway' }).click();
    await expect(ask(page)).toBeHidden();
    await expect(dialog(page)).toBeVisible();
  });
});
