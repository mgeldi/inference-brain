import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// F13: an engine the catalog configures itself (`facts=configured`: `[backends.*]` blocks, nothing
// installed or adopted through the product) is removable from the Engines screen. The row's menu and the
// engine's panel say "Remove from configuration…"; the confirm says that only the entry goes, never the
// files; a build models run on is **not** held back in the menu — the product service sees the whole
// configuration, names the rows in its refusal and leaves the file untouched, and the refusal lands in the
// open dialog with the hint of where a model moves. The fixture refuses the same cases as the service.
// Screenshots of the button, the confirm and the refusal, in English and German at 1280 x 860 in dark,
// go to target/agent/shots/ for the report.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** The path of a report screenshot; the directory is made. */
function agentShot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `en3-${name}.png`);
}

async function open(page: Page, lang: string): Promise<void> {
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&facts=configured&lang=${lang}&platform=linux&theme=dark#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[data-row]').first()).toBeVisible();
}

const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const menu = (page: Page, lang: 'en' | 'de'): Locator =>
  page.getByRole('menuitem', { name: lang === 'de' ? /Aus der Konfiguration entfernen/ : /Remove from configuration/ });

/** Opens the row's menu and returns its removal entry, shown and enabled. */
async function openRemoveEntry(page: Page, key: string, lang: 'en' | 'de'): Promise<Locator> {
  await row(page, key).getByRole('button', { name: /More actions|Weitere Aktionen/ }).click();
  const entry = menu(page, lang);
  await expect(entry).toBeVisible();
  await expect(entry).toBeEnabled();
  await expect(entry).not.toHaveAttribute('data-disabled', '');
  return entry;
}

test.describe('a_configured_engine_is_removed_from_the_configuration', () => {
  test('its menu entry and its panel offer the removal, enabled even where models run on it', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'en');
    // The engine no model of the page runs on: the entry is there and nothing holds it back.
    await (await openRemoveEntry(page, 'ninfer', 'en')).click();
    await dialog(page).getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog(page)).toHaveCount(0);
    // An engine models run on: enabled all the same — the service has the last word, in the dialog.
    const used = await openRemoveEntry(page, 'llama-cpp', 'en');
    await expect(used).not.toHaveAttribute('aria-disabled', 'true');
    // The shot waits until the menu or dialog has finished opening.
    await settled(page);
    await page.screenshot({ path: agentShot('menu-entry-en') });
    await page.keyboard.press('Escape');

    // The panel of a chosen engine offers the same removal and says what stays.
    await row(page, 'ninfer').getByRole('button').first().click();
    const panel = page.getByRole('button', { name: 'Remove from configuration…' });
    await expect(panel).toBeVisible();
    await expect(panel).toBeEnabled();
    await expect(page.getByText('Only the entry in the configuration goes. Its files are never touched.')).toBeVisible();
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    // The panel's removal sits inside the 1280 x 860 window the report screenshots are taken at.
    const box = await panel.boundingBox();
    expect(box, 'the panel button is drawn').not.toBeNull();
    if (box !== null) {
      expect(box.x).toBeGreaterThanOrEqual(0);
      expect(box.x + box.width).toBeLessThanOrEqual(1280);
      expect(box.y + box.height).toBeLessThanOrEqual(860);
    }
    await page.screenshot({ path: agentShot('panel-button-en') });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('the confirm says only the entry goes, and the removal takes the row out', async ({ page }) => {
    await open(page, 'en');
    await (await openRemoveEntry(page, 'ninfer', 'en')).click();
    // EN4: the entry of an engine whose label is the engine's own name is named by the engine once.
    await expect(dialog(page)).toContainText('Remove NInfer from the configuration?');
    await expect(dialog(page)).toContainText('Only the entry in the configuration goes. Its files are never touched.');
    // An engine of the configuration never gets the box: its files are not the app's to delete.
    await expect(dialog(page).getByRole('checkbox')).toHaveCount(0);
    // The shot waits until the menu or dialog has finished opening.
    await settled(page);
    await page.screenshot({ path: agentShot('confirm-en') });

    await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(row(page, 'ninfer')).toHaveCount(0);
    expect(await calls(page)).toContain('dispatch remove_runtime');
    // The toast names the engine by the name its owner gave the block, and says what stayed.
    await expect(toasts(page)).toContainText('ninfer is removed from the configuration');
    await expect(toasts(page)).toContainText('Its files were left where they are.');
    // The rest of the engine list is as it was.
    await expect(row(page, 'ninfer-gsq')).toBeVisible();
    await expect(row(page, 'llama-cpp')).toBeVisible();
  });

  test('an engine models run on is refused in the open dialog, with the rows named and the next step', async ({ page }) => {
    await open(page, 'en');
    await (await openRemoveEntry(page, 'llama-cpp', 'en')).click();
    await expect(dialog(page)).toContainText('Remove llama.cpp llama-cpp from the configuration?');
    await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
    // EN4: the rows are named as the Models screen names them, not by their key in the catalog file.
    await expect(dialog(page)).toContainText('Models run on it: Aster 35B-A3B, Dune Scout 17B-16E, Gale Code 24B. Nothing was changed.');
    await expect(dialog(page)).toContainText('A model moves to another engine on its own page (the Engine card), or is removed. Then this engine can go.');
    // Nothing left: the engine is still listed, and the dialog stayed open with its refusal.
    await expect(row(page, 'llama-cpp')).toBeVisible();
    await expect(dialog(page)).toBeVisible();
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: agentShot('refusal-in-use-en') });
  });

  // The pseudo locale `xx` stretches every word; its overflow check is `engines-configured.spec.ts`.
  for (const lang of ['en', 'de'] as const) {
    test(`reads the whole route in ${lang}: entry, confirm and refusal`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, lang);
      const german = lang === 'de';
      await (await openRemoveEntry(page, 'llama-cpp', lang)).click();
      await expect(dialog(page)).toContainText(german ? 'aus der Konfiguration entfernen?' : 'from the configuration?');
      await expect(dialog(page)).toContainText(
        german
          ? 'Nur der Eintrag in der Konfiguration verschwindet. Die Dateien bleiben unberührt.'
          : 'Only the entry in the configuration goes. Its files are never touched.',
      );
      await dialog(page).getByRole('button', { name: german ? 'Entfernen' : 'Remove', exact: true }).click();
      await expect(dialog(page)).toContainText(
        german
          // EN4: the display names of the rows, in both languages.
          ? 'Modelle laufen darauf: Aster 35B-A3B, Dune Scout 17B-16E, Gale Code 24B. Nichts wurde geändert.'
          : 'Models run on it: Aster 35B-A3B, Dune Scout 17B-16E, Gale Code 24B. Nothing was changed.',
      );
      await expect(dialog(page)).toContainText(
        german
          ? 'Ein Modell zieht auf seiner eigenen Seite (die Engine-Karte) auf eine andere Engine'
          : 'A model moves to another engine on its own page (the Engine card)',
      );
      // Both lines of the refusal are read inside the dialog: nothing is clipped and nothing leaves it.
      const refusal = dialog(page).getByText(german ? 'Modelle laufen darauf:' : 'Models run on it:', { exact: false });
      const hint = dialog(page).getByText(german ? 'Ein Modell zieht auf seiner eigenen Seite' : 'A model moves to another engine', { exact: false });
      await expect(refusal).toBeVisible();
      await expect(hint).toBeVisible();
      const frame = await dialog(page).boundingBox();
      for (const line of [refusal, hint]) {
        const box = await line.boundingBox();
        expect(box, 'the line is drawn').not.toBeNull();
        expect(frame, 'the dialog is drawn').not.toBeNull();
        if (box === null || frame === null) continue;
        expect(box.x, 'the line starts inside the dialog').toBeGreaterThanOrEqual(frame.x - 1);
        expect(box.x + box.width, 'the line ends inside the dialog').toBeLessThanOrEqual(frame.x + frame.width + 1);
        expect(box.y + box.height, 'the line is above the dialog edge').toBeLessThanOrEqual(frame.y + frame.height + 1);
      }
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`refusal-in-use-${lang}`) });
      await dialog(page).getByRole('button', { name: german ? 'Abbrechen' : 'Cancel' }).click();
      await expect(dialog(page)).toHaveCount(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }

  test('in German, the panel offers it, the menu names it and the confirm words it', async ({ page }) => {
    await open(page, 'de');
    await row(page, 'ninfer').getByRole('button').first().click();
    await expect(page.getByRole('button', { name: 'Aus der Konfiguration entfernen …' })).toBeVisible();
    await expect(page.getByText('Nur der Eintrag in der Konfiguration verschwindet. Die Dateien bleiben unberührt.')).toBeVisible();
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: agentShot('panel-button-de') });

    const entry = await openRemoveEntry(page, 'ninfer', 'de');
    await expect(entry).toContainText('Aus der Konfiguration entfernen …');
    // The shot waits until the menu or dialog has finished opening.
    await settled(page);
    await page.screenshot({ path: agentShot('menu-entry-de') });
    await entry.click();
    // EN4: the engine named once, in German too.
    await expect(dialog(page)).toContainText('NInfer aus der Konfiguration entfernen?');
    // The shot waits until the menu or dialog has finished opening.
    await settled(page);
    await page.screenshot({ path: agentShot('confirm-de') });
    await dialog(page).getByRole('button', { name: 'Abbrechen' }).click();
    await expect(toasts(page)).not.toContainText('aus der Konfiguration entfernt');
  });
});
