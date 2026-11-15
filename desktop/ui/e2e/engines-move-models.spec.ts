import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, sentCalls, settled, slowCalls, watch } from './helpers.ts';

// EN5: moving every model of one build onto another. The owner's PC (`facts=configured&ownstrata=3&
// installed=strata`: their own Strata with three models on it, and the tested Strata Inference Brain
// installed beside it, "Strata (cuda13)") shows both routes. In the remove dialog, the refusal "models run
// on it" now offers "Move all 3 to Strata (cuda13) and remove": it sends `move_models` and then the
// removal, and a row that stays (`shadowed=halo-e4b`, a model the user's own catalog defines) stops the
// removal and is listed with the reason. On the card of the installed build, "Move models here from
// Strata" asks first. The fixture service answers `move_models` as the product service does.
// Screenshots in English and German at 1280 x 860 in dark go to target/agent/shots/ for the report.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

/** The path of a report screenshot; the directory is made. */
function agentShot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `en5-${name}.png`);
}

const WORDS = {
  en: {
    removeEntry: 'Remove from configuration',
    removeAsk: 'Remove Strata from the configuration?',
    remove: 'Remove',
    cancel: 'Cancel',
    close: 'Close',
    refusal: 'Models run on it: Borealis 27B, Ember Flash, Halo E4B. Nothing was changed.',
    move: 'Move all 3 to Strata (cuda13) and remove',
    hint: 'Each model keeps its settings. A model that is running changes to Strata (cuda13) at its next start.',
    movedToast: 'Models moved to Strata (cuda13)',
    movedBody: 'Each keeps its settings. A model that is running changes at its next start.',
    removedToast: 'strata is removed from the configuration',
    partLead: '2 models moved to Strata (cuda13). These stay where they are:',
    noneLead: 'No model could move to Strata (cuda13). They stay where they are:',
    shadowed: 'Defined in your own catalog (catalog.toml), which this app does not change',
    keptNote: 'Nothing was removed: the models listed above still run on it.',
    here: 'Move models here from Strata',
    confirmTitle: 'Move 3 models from Strata to Strata (cuda13)?',
    confirmBody: 'Each model keeps its settings. A model that is running changes to Strata (cuda13) at its next start; nothing is stopped.',
    confirmHistory: 'The speed history and saved conversations of a model stay with the engine it ran on. Strata (cuda13) starts fresh.',
    confirm: 'Move models',
    models: 'Models on it',
  },
  de: {
    removeEntry: 'Aus der Konfiguration entfernen',
    removeAsk: 'Strata aus der Konfiguration entfernen?',
    remove: 'Entfernen',
    cancel: 'Abbrechen',
    close: 'Schließen',
    refusal: 'Modelle laufen darauf: Borealis 27B, Ember Flash, Halo E4B. Nichts wurde geändert.',
    move: 'Alle 3 auf Strata (cuda13) umziehen und entfernen',
    hint: 'Jedes Modell behält seine Einstellungen. Ein laufendes Modell wechselt erst bei seinem nächsten Start auf Strata (cuda13).',
    movedToast: 'Modelle auf Strata (cuda13) umgezogen',
    movedBody: 'Jedes behält seine Einstellungen. Ein laufendes Modell wechselt bei seinem nächsten Start.',
    removedToast: 'strata ist aus der Konfiguration entfernt',
    partLead: '2 Modelle sind auf Strata (cuda13) umgezogen. Diese bleiben, wo sie sind:',
    noneLead: 'Kein Modell konnte auf Strata (cuda13) umziehen. Sie bleiben, wo sie sind:',
    shadowed: 'Steht in deinem eigenen Katalog (catalog.toml), den diese App nicht ändert',
    keptNote: 'Es wurde nichts entfernt: Die oben genannten Modelle laufen noch darauf.',
    here: 'Modelle von Strata hierher umziehen',
    confirmTitle: '3 Modelle von Strata auf Strata (cuda13) umziehen?',
    confirmBody: 'Jedes Modell behält seine Einstellungen. Ein laufendes Modell wechselt erst bei seinem nächsten Start auf Strata (cuda13); nichts wird gestoppt.',
    confirmHistory: 'Geschwindigkeitsverlauf und gespeicherte Unterhaltungen eines Modells bleiben bei der Engine, auf der es lief. Strata (cuda13) beginnt neu.',
    confirm: 'Modelle umziehen',
    models: 'Modelle darauf',
  },
} as const;

type Lang = keyof typeof WORDS;

const QUERY = 'scenario=resident&facts=configured&ownstrata=3&installed=strata&platform=linux';
const row = (page: Page, key: string): Locator => page.locator(`[data-row="${key}"]`);
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });
const card = (page: Page): Locator => page.locator('[aria-labelledby="engine-card-title"]');

async function open(page: Page, lang: string, extra = ''): Promise<void> {
  await page.setViewportSize({ width: 1280, height: 860 });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${QUERY}${extra}&lang=${lang}&theme=dark#/engines`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(row(page, 'strata')).toBeVisible();
  await expect(row(page, 'strata-0.9.2')).toBeVisible();
  await slowCalls(page, 0);
}

/** Opens the remove dialog of the owner's own Strata and asks for the removal, which the service refuses. */
async function refuseRemoval(page: Page, lang: Lang): Promise<void> {
  await row(page, 'strata').getByRole('button', { name: /More actions|Weitere Aktionen/ }).click();
  await page.getByRole('menuitem', { name: new RegExp(WORDS[lang].removeEntry) }).click();
  await expect(dialog(page)).toContainText(WORDS[lang].removeAsk);
  await dialog(page).getByRole('button', { name: WORDS[lang].remove, exact: true }).click();
  await expect(dialog(page)).toContainText(WORDS[lang].refusal);
}

/** The card of the chosen build says `count` models run on it. */
async function expectModels(page: Page, lang: Lang, count: number): Promise<void> {
  await expect(card(page)).toContainText(new RegExp(`${WORDS[lang].models}\\s*${String(count)}(?!\\d)`));
}

/** The actions the page sent since `slowCalls`, by name and the fields that matter. */
async function sent(page: Page): Promise<string[]> {
  const actions = await sentCalls(page);
  return actions.map((action) => {
    const { action: name, from, to, id } = action as { action: string; from?: string; to?: string; id?: string };
    return [name, from, to, id].filter((part) => part !== undefined).join(' ');
  });
}

for (const lang of ['en', 'de'] as const) {
  test.describe(`moving_the_models_of_an_engine_in_${lang}`, () => {
    test('the refusal of the removal offers to move all of them and remove, and it does both', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, lang);
      await refuseRemoval(page, lang);
      // The confirm that would only be refused again is gone; the move is the primary button.
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].remove, exact: true })).toHaveCount(0);
      const move = dialog(page).getByRole('button', { name: WORDS[lang].move, exact: true });
      await expect(move).toBeVisible();
      await expect(move).toBeEnabled();
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].cancel })).toBeEnabled();
      await expect(dialog(page)).toContainText(WORDS[lang].hint);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`remove-offer-${lang}`) });

      await move.click();
      await expect(dialog(page)).toHaveCount(0);
      // The engine is gone and the models run on the build beside it.
      await expect(row(page, 'strata')).toHaveCount(0);
      await expect(row(page, 'strata-0.9.2')).toBeVisible();
      // The first removal was the one the service refused; then the move, then the removal again.
      expect(await sent(page)).toEqual(['remove_runtime strata', 'move_models strata strata-0.9.2', 'remove_runtime strata']);
      await expect(toasts(page)).toContainText(WORDS[lang].movedToast);
      await expect(toasts(page)).toContainText(WORDS[lang].removedToast);
      await row(page, 'strata-0.9.2').getByRole('button').first().click();
      await expectModels(page, lang, 3);
      await expect(card(page).getByRole('button', { name: WORDS[lang].here })).toHaveCount(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('a row the user’s own catalog defines stays: the removal stops and the row is listed with the reason', async ({ page }) => {
      await open(page, lang, '&shadowed=halo-e4b');
      await refuseRemoval(page, lang);
      await dialog(page).getByRole('button', { name: WORDS[lang].move, exact: true }).click();
      // The others moved; the dialog stays open and lists the one that did not, by the name the Models screen shows.
      const kept = dialog(page).locator('[data-kept]');
      await expect(kept).toContainText(WORDS[lang].partLead);
      await expect(kept).toContainText('Halo E4B');
      await expect(kept).toContainText(WORDS[lang].shadowed);
      expect(await kept.innerText()).not.toContain('halo-e4b');
      await expect(dialog(page)).toContainText(WORDS[lang].keptNote);
      // Nothing more to press but the way out: asking again would be refused the same way.
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].move, exact: true })).toHaveCount(0);
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].remove, exact: true })).toHaveCount(0);
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].close, exact: true }).first()).toBeEnabled();
      // The refused removal and the move: no second removal was asked for.
      expect(await sent(page)).toEqual(['remove_runtime strata', 'move_models strata strata-0.9.2']);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`kept-${lang}`) });

      // The footer's Close, not the corner's: in German the toast of the move covers the corner's, and a click on it waits until the toast has gone.
      await dialog(page).getByRole('button', { name: WORDS[lang].close, exact: true }).last().click();
      await expect(dialog(page)).toHaveCount(0);
      // The engine is still there, with the one model on it; the build beside it has the other two.
      await expect(row(page, 'strata')).toBeVisible();
      await row(page, 'strata').getByRole('button').first().click();
      await expectModels(page, lang, 1);
      await expect(toasts(page)).toContainText(WORDS[lang].movedToast);
    });

    test('when no row can move, the failure lists them all and changes nothing', async ({ page }) => {
      await open(page, lang, '&shadowed=halo-e4b,borealis-27b,ember-flash');
      await refuseRemoval(page, lang);
      await dialog(page).getByRole('button', { name: WORDS[lang].move, exact: true }).click();
      const kept = dialog(page).locator('[data-kept]');
      await expect(kept).toContainText(WORDS[lang].noneLead);
      await expect(kept.locator('li')).toHaveCount(3);
      await expect(dialog(page)).toContainText(WORDS[lang].keptNote);
      await settled(page);
      await page.screenshot({ path: agentShot(`none-moved-${lang}`) });
      await dialog(page).getByRole('button', { name: WORDS[lang].close, exact: true }).first().click();
      await row(page, 'strata').getByRole('button').first().click();
      await expectModels(page, lang, 3);
      await expect(toasts(page)).not.toContainText(WORDS[lang].movedToast);
    });

    test('the card of the build beside asks first, says what stays, and moves the models here', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, lang);
      // The owner’s own engine has the models and no one to take them from; the build beside it can take them.
      await row(page, 'strata').getByRole('button').first().click();
      await expect(card(page).getByRole('button', { name: WORDS[lang].here })).toHaveCount(0);
      await row(page, 'strata-0.9.2').getByRole('button').first().click();
      const here = card(page).getByRole('button', { name: WORDS[lang].here });
      await expect(here).toBeVisible();
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await page.screenshot({ path: agentShot(`card-${lang}`) });

      await here.click();
      await expect(dialog(page)).toContainText(WORDS[lang].confirmTitle);
      await expect(dialog(page)).toContainText(WORDS[lang].confirmBody);
      await expect(dialog(page)).toContainText(WORDS[lang].confirmHistory);
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`confirm-${lang}`) });
      // Asking is not doing: Cancel sends nothing.
      await dialog(page).getByRole('button', { name: WORDS[lang].cancel }).click();
      await expect(dialog(page)).toHaveCount(0);
      expect(await sent(page)).toEqual([]);

      await here.click();
      await dialog(page).getByRole('button', { name: WORDS[lang].confirm, exact: true }).click();
      await expect(dialog(page)).toHaveCount(0);
      expect(await sent(page)).toEqual(['move_models strata strata-0.9.2']);
      await expect(toasts(page)).toContainText(WORDS[lang].movedToast);
      await expect(toasts(page)).toContainText(WORDS[lang].movedBody);
      // The models are here now; the engine they left is still listed, with none.
      await expect(card(page).getByRole('button', { name: WORDS[lang].here })).toHaveCount(0);
      await expect(row(page, 'strata')).toBeVisible();
      await expectModels(page, lang, 3);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('the card’s move lists the rows that stay and keeps the dialog open', async ({ page }) => {
      await open(page, lang, '&shadowed=halo-e4b');
      await row(page, 'strata-0.9.2').getByRole('button').first().click();
      await card(page).getByRole('button', { name: WORDS[lang].here }).click();
      await dialog(page).getByRole('button', { name: WORDS[lang].confirm, exact: true }).click();
      const kept = dialog(page).locator('[data-kept]');
      await expect(kept).toContainText(WORDS[lang].partLead);
      await expect(kept).toContainText('Halo E4B');
      await expect(kept).toContainText(WORDS[lang].shadowed);
      // Nothing to ask again: the way out is all that is left.
      await expect(dialog(page).getByRole('button', { name: WORDS[lang].confirm, exact: true })).toHaveCount(0);
      expect(await sent(page)).toEqual(['move_models strata strata-0.9.2']);
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: agentShot(`card-kept-${lang}`) });
      // The footer's Close, not the corner's: in German the toast of the move covers the corner's.
      await dialog(page).getByRole('button', { name: WORDS[lang].close, exact: true }).last().click();
      await expect(dialog(page)).toHaveCount(0);
      await expectModels(page, lang, 2);
    });
  });
}

test.describe('moving_the_models_of_an_engine_where_there_is_nowhere_to_go', () => {
  test('without a second build of the kind the removal is refused as before, with no move on offer', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 860 });
    await page.goto('/?scenario=resident&facts=configured&ownstrata=3&platform=linux&lang=en#/engines');
    await ready(page);
    await row(page, 'strata').getByRole('button', { name: /More actions/ }).click();
    await page.getByRole('menuitem', { name: /Remove from configuration/ }).click();
    await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
    await expect(dialog(page)).toContainText('Models run on it: Borealis 27B, Ember Flash, Halo E4B. Nothing was changed.');
    await expect(dialog(page)).toContainText('A model moves to another engine on its own page');
    await expect(dialog(page).getByRole('button', { name: /Move all/ })).toHaveCount(0);
    await expect(dialog(page).getByRole('button', { name: 'Remove', exact: true })).toBeDisabled();
  });
});

// The pseudo locale `xx` stretches every word: the offer, the list of rows that stay and the confirm stay
// inside their dialog, whatever the words say (the flow is found by position, not by words).
test('the dialogs and the card of the move fit when every word is longer', async ({ page }) => {
  await open(page, 'xx', '&shadowed=halo-e4b');
  await row(page, 'strata').getByRole('button').last().click();
  await page.getByRole('menuitem').last().click();
  await expect(dialog(page)).toBeVisible();
  const last = (): Locator => dialog(page).getByRole('button').last();
  await last().click();
  await expect(dialog(page).locator('[data-kept]')).toHaveCount(0);
  await expect(dialog(page).getByText('Strata', { exact: false }).first()).toBeVisible();
  await settled(page);
  await inside(page, dialog(page), last());
  await last().click();
  await expect(dialog(page).locator('[data-kept]')).toBeVisible();
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  for (const line of await dialog(page).locator('[data-kept] li').all()) await inside(page, dialog(page), line);
  await dialog(page).getByRole('button').last().click();
  await row(page, 'strata-0.9.2').getByRole('button').first().click();
  await card(page).locator('[data-move-here] button').click();
  await expect(dialog(page)).toBeVisible();
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await inside(page, dialog(page), last());
  expect(await seriousViolations(page)).toEqual([]);
});

/** `part` lies inside the box of `frame`. */
async function inside(_page: Page, frame: Locator, part: Locator): Promise<void> {
  const outer = await frame.boundingBox();
  const box = await part.boundingBox();
  expect(outer, 'the dialog is drawn').not.toBeNull();
  expect(box, 'the part is drawn').not.toBeNull();
  if (outer === null || box === null) return;
  expect(box.x).toBeGreaterThanOrEqual(outer.x - 1);
  expect(box.x + box.width).toBeLessThanOrEqual(outer.x + outer.width + 1);
  expect(box.y + box.height).toBeLessThanOrEqual(outer.y + outer.height + 1);
}
