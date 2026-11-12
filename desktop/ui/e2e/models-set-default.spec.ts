import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// "Set as default" in the menu of a model row (cards and list): offered for every row but the default,
// sends set_default_model, says how it ended in a toast, and moves the small "Default" tag to the new row.
// AR2 put "Archive…" between it and "Remove…", so the menu's entries and their order are asserted in
// full: the default's own card carries the archive entry disabled with its reason, and no card of the
// `ready` scenario is archived, so its menu is the three entries of a live row.
// Fixture mode only; screenshots go to target/desktop-shots/models-set-default/.

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens the Models page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const cards = (page: Page): Locator => page.getByRole('main').getByRole('list').getByRole('listitem');
const card = (page: Page, name: string): Locator => cards(page).filter({ has: page.getByRole('heading', { name }) });
const listRow = (page: Page, name: string): Locator => page.locator('table').getByRole('row').filter({ has: page.getByRole('button', { name, exact: true }) });
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });

const WORDS = {
  en: { menu: (model: string) => `More actions for ${model}`, item: 'Set as default', archive: 'Archive…', reasonDefault: 'The default model: name another default first', remove: 'Remove…', tag: 'Default', done: 'Borealis 27B is the default model now', failed: 'The default model was not changed' },
  de: { menu: (model: string) => `Weitere Aktionen für ${model}`, item: 'Als Standard setzen', archive: 'Archivieren…', reasonDefault: 'Das Standardmodell: erst ein anderes Standardmodell wählen', remove: 'Entfernen…', tag: 'Standard', done: 'Borealis 27B ist jetzt das Standardmodell', failed: 'Das Standardmodell wurde nicht geändert' },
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

const sentActions = (page: Page): Promise<Record<string, unknown>[]> => page.evaluate(() => [...(Reflect.get(window, 'ibSent') as Record<string, unknown>[])]);

/** The names of the cards that carry the default tag. */
async function taggedCards(page: Page, tag: string): Promise<string[]> {
  const names = await cards(page).evaluateAll((items, label) => items.filter((item) => [...item.querySelectorAll('span')].some((span) => span.textContent === label)).map((item) => item.querySelector('h3')?.textContent ?? ''), tag);
  return names;
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`only the default model's card has the tag, and its menu does not offer the entry (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`);

    expect(await taggedCards(page, words.tag)).toEqual(['Swift 1.5 IQ3_S']);
    await expect(card(page, 'Swift 1.5 IQ3_S').getByText(words.tag, { exact: true })).toBeVisible();
    await settled(page);
    await page.screenshot({ path: shotPath('models-set-default', 'tag', `dark-${lang}`) });

    await card(page, 'Swift 1.5 IQ3_S').getByRole('button', { name: words.menu('Swift 1.5 IQ3_S') }).click();
    // AR2 adds "Archive…" to every card's menu: the default's own card carries it disabled, with the
    // reason under it, and "Remove…" stays last.
    await expect(page.getByRole('menuitem')).toHaveCount(2);
    await expect(page.getByRole('menuitem', { name: words.archive })).toBeDisabled();
    await expect(page.getByRole('menuitem', { name: words.archive })).toContainText(words.reasonDefault);
    await expect(page.getByRole('menuitem', { name: words.remove })).toHaveCount(1);
    await expect(page.getByRole('menuitem', { name: words.item })).toHaveCount(0);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test(`the menu of another card offers the entry before "${words.remove}", and choosing it moves the tag and says so (${lang})`, async ({ page }) => {
    await open(page, `scenario=ready&lang=${lang}`);
    await recordActions(page);

    await card(page, 'Borealis 27B').getByRole('button', { name: words.menu('Borealis 27B') }).click();
    const items = page.getByRole('menuitem');
    await expect(items).toHaveCount(3);
    await expect(items.nth(0)).toHaveText(words.item);
    await expect(items.nth(1)).toHaveText(words.archive);
    await expect(items.nth(2)).toHaveText(words.remove);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('models-set-default', 'menu', `dark-${lang}`) });

    await items.nth(0).click();

    await expect(toasts(page)).toContainText(words.done);
    expect(await sentActions(page)).toEqual([{ action: 'set_default_model', key: 'borealis-27b' }]);
    await expect.poll(() => taggedCards(page, words.tag)).toEqual(['Borealis 27B']);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    await page.screenshot({ path: shotPath('models-set-default', 'moved', `dark-${lang}`) });

    // the old default now offers the entry, the new one no longer does
    await card(page, 'Swift 1.5 IQ3_S').getByRole('button', { name: words.menu('Swift 1.5 IQ3_S') }).click();
    await expect(page.getByRole('menuitem', { name: words.item })).toBeVisible();
    await page.keyboard.press('Escape');
    await card(page, 'Borealis 27B').getByRole('button', { name: words.menu('Borealis 27B') }).click();
    await expect(page.getByRole('menuitem', { name: words.item })).toHaveCount(0);
  });
}

test('the list view has the same entry and shows the tag beside the name', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&view=list');
  await recordActions(page);

  await expect(listRow(page, 'Swift 1.5 IQ3_S').getByText('Default', { exact: true })).toBeVisible();
  await expect(page.locator('table').getByText('Default', { exact: true })).toHaveCount(1);
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('models-set-default', 'list-tag', 'dark-en') });

  await listRow(page, 'Halo E4B').getByRole('button', { name: 'More actions for Halo E4B' }).click();
  await page.getByRole('menuitem', { name: 'Set as default' }).click();

  await expect(listRow(page, 'Halo E4B').getByText('Default', { exact: true })).toBeVisible();
  await expect(listRow(page, 'Swift 1.5 IQ3_S').getByText('Default', { exact: true })).toHaveCount(0);
  expect(await sentActions(page)).toEqual([{ action: 'set_default_model', key: 'halo-e4b' }]);
});

test('a refusal is said in a toast in the daemon\'s words, and the tag stays where it was', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await refuseNext(page, 'The catalog is read-only.', 'job');

  await card(page, 'Borealis 27B').getByRole('button', { name: 'More actions for Borealis 27B' }).click();
  await page.getByRole('menuitem', { name: 'Set as default' }).click();

  await expect(toasts(page)).toContainText(WORDS.en.failed);
  await expect(toasts(page)).toContainText('The catalog is read-only.');
  expect(await taggedCards(page, 'Default')).toEqual(['Swift 1.5 IQ3_S']);
  await card(page, 'Borealis 27B').getByRole('button', { name: 'More actions for Borealis 27B' }).click();
  await expect(page.getByRole('menuitem', { name: 'Set as default' })).toBeVisible();
});

test('the default model of Settings follows the choice made on the Models page', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en');
  await card(page, 'Gale Code 24B').getByRole('button', { name: 'More actions for Gale Code 24B' }).click();
  await page.getByRole('menuitem', { name: 'Set as default' }).click();
  await expect(toasts(page)).toContainText('Gale Code 24B is the default model now');

  await page.evaluate(() => {
    window.location.hash = '#/settings';
  });
  await expect(page.locator('[data-setting="general-default-model"]').getByRole('combobox')).toContainText('Gale Code 24B');
  expect(await calls(page)).toContain('dispatch set_default_model');
});
