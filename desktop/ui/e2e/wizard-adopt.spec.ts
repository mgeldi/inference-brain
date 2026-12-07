import { expect, test, type Locator, type Page } from '@playwright/test';

import { chooseManually, ready, sayAdopt, settled, shotPath, watch } from './helpers.ts';

// Adopting an engine from the setup wizard (B3 of the l3 review). The wizard's engine step opens the same
// AdoptDialog as the Engines screen, and the dialog shows, in its empty version field, the version the engine
// facts say this release pins. The wizard once gave the dialog no way to read them: the window threw while it
// drew the dialog and showed "could not draw its window". The whole way is walked here in the real page: the
// card, the primary button, the dialog with its placeholder, the folder, the registration, the step after it.

interface Fixture {
  productSnapshot(): Promise<{ runtimes: { id: string; backend: string; ownership: string; program: string }[] }>;
}

const primary = (page: Page): Locator => page.locator('footer').getByRole('button').last();
const adopt = (dialog: Locator): Locator => dialog.getByRole('button', { name: /^(Adopt|Übernehmen)$/ });

async function openEngineStep(page: Page, lang: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=empty&lang=${lang}&theme=dark#/wizard`);
  await ready(page);
  await chooseManually(page);
  await expect(page.getByRole('radio').first()).toBeVisible();
}

/** What the native picker answers in the fixture from now on. */
function answerPicker(page: Page, path: string): Promise<void> {
  return page.evaluate((answer) => {
    const api = Reflect.get(window, 'ibFixture') as { pickPath: (kind: 'file' | 'folder') => Promise<string | null> };
    const asked = api.pickPath.bind(api);
    api.pickPath = (kind) => asked(kind).then(() => answer);
  }, path);
}

for (const lang of ['en', 'de'] as const) {
  test.describe(`adopting from the setup wizard in ${lang}`, () => {
    test('the dialog opens with the pin of the engine facts, adopts the engine and the step is done', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await openEngineStep(page, lang);
      // A Linux PC can install PolyStrata; the person who has one of their own meets the adopt route where the product has no recipe.
      await sayAdopt(page, ['polystrata']);
      await page.locator('[role="radio"][value="polystrata"]').click();
      await primary(page).click();
      const dialog = page.getByRole('dialog');
      await expect(dialog).toBeVisible();
      // The window did not fall back to its error screen, and the version field names what the facts pin for PolyStrata.
      await expect(page.getByText(/could not draw its window|konnte sein Fenster nicht zeichnen/)).toHaveCount(0);
      await expect(dialog.getByLabel('Version')).toHaveAttribute('placeholder', '0.2.20-poly.12');
      // Another engine of the same dialog reads its own pin.
      await dialog.getByRole('combobox').first().click();
      await page.getByRole('option', { name: /^vLLM$/ }).click();
      await expect(dialog.getByLabel('Version')).toHaveAttribute('placeholder', '0.34.0');
      await dialog.getByRole('combobox').first().click();
      await page.getByRole('option', { name: /^PolyStrata$/ }).click();
      await expect(dialog.getByLabel('Version')).toHaveAttribute('placeholder', '0.2.20-poly.12');
      await answerPicker(page, '/opt/engines/polystrata');
      await dialog.getByRole('group').first().getByRole('button').first().click();
      await expect(dialog.getByLabel(lang === 'en' ? 'Program' : 'Programm')).toHaveValue(/\/opt\/engines\/polystrata\/.+/);
      await settled(page);
      await page.screenshot({ path: shotPath('l3', 'wizard-adopt', lang) });

      await adopt(dialog).click();
      await expect(dialog).toHaveCount(0);
      const runtimes = (await page.evaluate(() => (Reflect.get(window, 'ibFixture') as Fixture).productSnapshot())).runtimes;
      expect(runtimes).toEqual([expect.objectContaining({ backend: 'polystrata', ownership: 'adopted' })]);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  });
}
