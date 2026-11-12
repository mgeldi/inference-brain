import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// EN4: the Engines screen offers the tested build **beside** an engine of the owner's own configuration
// (`facts=configured` with `ownstrata=1`: their Strata 0.1.55, a model runs on it, and nothing of that
// family was installed by the product). The offer is a row after the builds, in the family, with words
// of its own — the tested version, and the promise that the engine that is there stays — and its Install
// button opens the same plan the first set-up opens. The same PC is where the owner tried to remove
// their own Strata: the title no longer says the engine twice ("Strata", not "Strata strata"), the
// refusal names the rows by the names the Models screen shows, and after a refusal the product states
// with a code the confirm button is gone: clicking it again could only ask for the same sentence.
// Screenshots in English and German at 1280 x 860 in dark go to target/agent/shots/ for the report.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** The path of a report screenshot; the directory is made. */
function agentShot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `en4-${name}.png`);
}

const WORDS = {
  en: {
    install: 'Install',
    cancel: 'Cancel',
    title: 'Tested 0.9.2 from Inference Brain',
    rowName: 'Tested version',
    state: 'Installs version 0.9.2 (tested)',
    line:
      'Beside your own Strata: Inference Brain downloads the tested version and looks after it. Yours stays as it is; a model moves to it on its own page.',
    plan: 'Install Strata 0.9.2',
    remove: 'Remove',
    removeEntry: 'Remove from configuration',
    ask: 'Remove Strata from the configuration?',
    refusal: 'Models run on it: Ember Flash, Swift 1.5 IQ3_S. Nothing was changed.',
    hint: 'A model moves to another engine on its own page',
  },
  de: {
    install: 'Installieren',
    cancel: 'Abbrechen',
    title: 'Getestete 0.9.2 von Inference Brain',
    rowName: 'Getestete Version',
    state: 'Installierbar: Version 0.9.2 (getestet)',
    line:
      'Neben deiner eigenen Strata: Inference Brain lädt die getestete Version herunter und kümmert sich um sie. Deine bleibt, wie sie ist; ein Modell wechselt auf seiner eigenen Seite dorthin.',
    plan: 'Strata 0.9.2 installieren',
    remove: 'Entfernen',
    removeEntry: 'Aus der Konfiguration entfernen',
    ask: 'Strata aus der Konfiguration entfernen?',
    refusal: 'Modelle laufen darauf: Ember Flash, Swift 1.5 IQ3_S. Nichts wurde geändert.',
    hint: 'Ein Modell zieht auf seiner eigenen Seite',
  },
} as const;

type Lang = keyof typeof WORDS;

const QUERY = 'scenario=ready&facts=configured&ownstrata=1&platform=linux';
const besideRow = (page: Page): Locator => page.locator('[data-row="missing:strata"]');
const ownRow = (page: Page): Locator => page.locator('[data-row="strata"]');
const dialog = (page: Page): Locator => page.getByRole('dialog');
const panel = (page: Page): Locator => page.locator('#engine-card-title');

async function open(page: Page, lang: Lang): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${QUERY}&lang=${lang}&theme=dark#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(besideRow(page)).toBeVisible();
}

/** Opens the menu of the owner's own Strata and returns its removal entry. */
async function openRemoveEntry(page: Page, lang: Lang): Promise<Locator> {
  await ownRow(page).getByRole('button', { name: /More actions|Weitere Aktionen/ }).click();
  const entry = page.getByRole('menuitem', { name: WORDS[lang].removeEntry });
  await expect(entry).toBeVisible();
  await expect(entry).toBeEnabled();
  return entry;
}

for (const lang of ['en', 'de'] as const) {
  test.describe(`the_tested_build_beside_your_own_in_${lang}`, () => {
    test('is a row of its own in the family, says the version and what stays, and opens the plan', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await page.setViewportSize({ width: 1280, height: 860 });
      await open(page, lang);
      // The row is in the Strata family, after the owner's own build, and says the tested version.
      // The row's name is short enough for the column; the version stands in its state line, and the
      // panel's title names both.
      await expect(besideRow(page)).toContainText(WORDS[lang].rowName);
      await expect(besideRow(page)).toContainText(WORDS[lang].state);
      await expect(besideRow(page).getByRole('button', { name: WORDS[lang].install, exact: true })).toBeEnabled();
      // The owner's own engine keeps its row above it: nothing about it is renamed.
      await expect(ownRow(page)).toBeVisible();
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: agentShot(`row-${lang}`) });

      // Its panel says what the offer does beside the engine that is already there.
      await besideRow(page).getByRole('button', { name: WORDS[lang].rowName }).click();
      await expect(panel(page)).toHaveText(WORDS[lang].title);
      await expect(page.locator('main')).toContainText(WORDS[lang].line);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: agentShot(`panel-${lang}`) });

      // Its button opens the install dialog the first set-up opens, for the tested version.
      await besideRow(page).getByRole('button', { name: WORDS[lang].install, exact: true }).click();
      await expect(dialog(page)).toBeVisible();
      await expect(dialog(page)).toContainText(WORDS[lang].plan);
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`plan-${lang}`) });
      await dialog(page).getByRole('button', { name: WORDS[lang].cancel }).click();
      await expect(dialog(page)).toHaveCount(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('the remove dialog of the owner’s own engine names it once, and says the refusal by the model’s name', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 860 });
      await open(page, lang);
      await (await openRemoveEntry(page, lang)).click();
      // The title: the engine once, not "Strata strata".
      await expect(dialog(page)).toContainText(WORDS[lang].ask);
      expect(await dialog(page).innerText()).not.toMatch(/Strata strata|strata Strata/i);
      await settled(page);
      await page.screenshot({ path: agentShot(`remove-ask-${lang}`) });

      // The refusal names the rows as the Models screen names them, and the hint says where one moves.
      const confirm = dialog(page).getByRole('button', { name: WORDS[lang].remove, exact: true });
      await expect(confirm).toBeEnabled();
      await confirm.click();
      await expect(dialog(page)).toContainText(WORDS[lang].refusal);
      await expect(dialog(page)).toContainText(WORDS[lang].hint);
      expect(await dialog(page).innerText()).not.toContain('ember-flash');
      await settled(page);
      await page.screenshot({ path: agentShot(`remove-refusal-${lang}`) });
    });

    test('after a refusal the product states with a code, the confirm is gone and Cancel stays', async ({ page }) => {
      await page.setViewportSize({ width: 1280, height: 860 });
      await open(page, lang);
      await (await openRemoveEntry(page, lang)).click();
      const confirm = dialog(page).getByRole('button', { name: WORDS[lang].remove, exact: true });
      await confirm.click();
      await expect(dialog(page)).toContainText(WORDS[lang].refusal);
      await expect(confirm).toBeDisabled();
      // It reads as off, not only behaves as off: the shipped style dims it.
      expect(Number(await confirm.evaluate((element) => getComputedStyle(element).opacity))).toBeLessThan(1);
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].cancel })).toBeEnabled();
      // It says the same, so there is nothing to gain by pressing it again: no second attempt is sent.
      await expect(confirm).toHaveCount(1);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await dialog(page).getByRole('button', { name: WORDS[lang].cancel }).click();
      await expect(dialog(page)).toHaveCount(0);
    });

    test('the row, its button and the whole line of the offer fit at 1440, 1280 and 1000', async ({ page }) => {
      await open(page, lang);
      for (const [width, height] of [
        [1440, 900],
        [1280, 860],
        [1000, 800],
      ] as const) {
        await page.setViewportSize({ width, height });
        await settled(page);
        // The offer's button shows its whole label inside its cell: not clipped, not dimmed to an ellipsis.
        const action = await besideRow(page)
          .getByRole('button', { name: WORDS[lang].install, exact: true })
          .evaluate((button) => {
            const box = button.getBoundingClientRect();
            const cell = button.closest('td')?.getBoundingClientRect();
            return {
              clipped: button.scrollWidth > button.clientWidth + 1,
              ellipsis: getComputedStyle(button).textOverflow === 'ellipsis' && button.scrollWidth > button.clientWidth,
              outside: cell === undefined ? false : box.right > cell.right + 1 || box.left < cell.left - 1,
            };
          });
        expect(action, `${String(width)} px`).toEqual({ clipped: false, ellipsis: false, outside: false });
        // The row's name may be shortened by the column, so the whole words are carried by its tooltip.
        await expect(besideRow(page).getByRole('button', { name: WORDS[lang].rowName })).toHaveAttribute('title', WORDS[lang].rowName);
        // The whole line of the offer is drawn: it is not cut off, and it stays inside the page.
        await besideRow(page).getByRole('button', { name: WORDS[lang].rowName }).click();
        const line = page.getByText(WORDS[lang].line, { exact: false });
        await expect(line).toBeVisible();
        const cut = await line.evaluate((element) => element.scrollHeight > element.clientHeight + 1 || element.scrollWidth > element.clientWidth + 1);
        expect(cut, `${String(width)} px`).toBe(false);
        const box = await line.boundingBox();
        const main = await page.locator('main').boundingBox();
        expect(box, 'the line is drawn').not.toBeNull();
        expect(main, 'the page is drawn').not.toBeNull();
        if (box === null || main === null) continue;
        expect(box.x, 'the line starts inside the page').toBeGreaterThanOrEqual(main.x - 1);
        expect(box.x + box.width, 'the line ends inside the page').toBeLessThanOrEqual(main.x + main.width + 1);
        expect(await overflow(page), `${String(width)} px`).toBeLessThanOrEqual(0);
      }
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
    });
  });
}
