import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// Removing a model from the Models screen: the row's menu, the dialog (title in both languages, the box that
// also deletes the model file, only for a row that has one), the action it sends, a model that is loaded
// being held back, and a refusal staying in the dialog. Fixture mode only; screenshots go to
// target/desktop-shots/model-remove/.

/** Opens the Models page of the fixture build. `query` is the fixture's options. */
async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const cards = (page: Page): Locator => page.getByRole('main').getByRole('list').getByRole('listitem');
const card = (page: Page, name: string): Locator => cards(page).filter({ has: page.getByRole('heading', { name }) });
const dialog = (page: Page): Locator => page.getByRole('dialog');
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ });

const WORDS = {
  en: { menu: (model: string) => `More actions for ${model}`, item: 'Remove…', confirm: 'Remove', cancel: 'Cancel', title: (model: string) => `Remove ${model}?`, size: '16.5 GB', done: 'Borealis 27B was removed', reason: 'Unload it first' },
  de: { menu: (model: string) => `Weitere Aktionen für ${model}`, item: 'Entfernen…', confirm: 'Entfernen', cancel: 'Abbrechen', title: (model: string) => `${model} entfernen?`, size: '16,5 GB', done: 'Borealis 27B wurde entfernt', reason: 'Erst entladen' },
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

function sentActions(page: Page): Promise<{ action: string; key?: string; delete_artifact?: boolean }[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibSent') as { action: string }[])]);
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`in ${lang}`, () => {
    test('the menu of a card opens the dialog, which names the model and offers the file, off at first', async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=resident&lang=${lang}`);
      await card(page, 'Borealis 27B').getByRole('button', { name: words.menu('Borealis 27B') }).click();
      await page.getByRole('menuitem', { name: words.item }).click();

      await expect(dialog(page)).toBeVisible();
      await expect(dialog(page).getByRole('heading', { name: words.title('Borealis 27B') })).toBeVisible();
      const box = dialog(page).getByRole('checkbox');
      await expect(box).not.toBeChecked();
      await expect(box).toHaveAccessibleName(new RegExp(`\\(${words.size.replace(' ', '\\s')}\\)`));
      await expect(dialog(page).getByRole('button', { name: words.confirm, exact: true })).toBeVisible();
      await expect(dialog(page).getByRole('button', { name: words.cancel, exact: true })).toBeVisible();
      await settled(page);
      expect(await seriousViolations(page)).toEqual([]);
      await page.screenshot({ path: shotPath('model-remove', 'dialog', `dark-${lang}`) });

      // Cancel changes nothing and gives the focus back to the row's menu.
      await dialog(page).getByRole('button', { name: words.cancel, exact: true }).click();
      await expect(dialog(page)).toHaveCount(0);
      await expect(card(page, 'Borealis 27B')).toHaveCount(1);
      expect(await calls(page)).not.toContain('dispatch remove_model');
      await expect(card(page, 'Borealis 27B').getByRole('button', { name: words.menu('Borealis 27B') })).toBeFocused();
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });

    test('removing keeps the file unless the box is ticked, then the card leaves the list and a toast says so', async ({ page }) => {
      await open(page, `scenario=resident&lang=${lang}`);
      await recordActions(page);
      await card(page, 'Borealis 27B').getByRole('button', { name: words.menu('Borealis 27B') }).click();
      await page.getByRole('menuitem', { name: words.item }).click();
      await dialog(page).getByRole('button', { name: words.confirm, exact: true }).click();

      await expect(dialog(page)).toHaveCount(0);
      await expect(card(page, 'Borealis 27B')).toHaveCount(0);
      await expect(cards(page)).toHaveCount(7);
      await expect(toasts(page)).toContainText(words.done);
      expect(await sentActions(page)).toEqual([{ action: 'remove_model', key: 'borealis-27b', delete_artifact: false }]);
    });
  });
}

test('a ticked box asks the service to delete the file too', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en');
  await recordActions(page);
  await card(page, 'Ember Flash').getByRole('button', { name: 'More actions for Ember Flash' }).click();
  await page.getByRole('menuitem', { name: /Remove…/ }).click();
  await dialog(page).getByRole('checkbox').check();
  await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();

  await expect(card(page, 'Ember Flash')).toHaveCount(0);
  await expect(toasts(page)).toContainText('Ember Flash was removed');
  await expect(toasts(page)).toContainText('The model file was deleted too.');
  expect(await sentActions(page)).toEqual([{ action: 'remove_model', key: 'ember-flash', delete_artifact: true }]);
});

test('a model whose file is not on this PC offers no box', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en');
  await card(page, 'Gale Code 24B').getByRole('button', { name: 'More actions for Gale Code 24B' }).click();
  await page.getByRole('menuitem', { name: /Remove…/ }).click();

  await expect(dialog(page).getByRole('heading', { name: 'Remove Gale Code 24B?' })).toBeVisible();
  await expect(dialog(page).getByRole('checkbox')).toHaveCount(0);
  await expect(dialog(page)).toContainText('Its file is not on this PC any more.');
  // The role that points to it is named, and does not hold the removal back.
  await expect(dialog(page)).toContainText('Roles that go with it: coder.');
  await settled(page);
  await page.screenshot({ path: shotPath('model-remove', 'dialog-gone', 'dark-en') });
  await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(card(page, 'Gale Code 24B')).toHaveCount(0);
});

for (const lang of ['en', 'de'] as const) {
  test(`a model that is loaded cannot be removed: the entry is dimmed and says why (${lang})`, async ({ page }) => {
    const words = WORDS[lang];
    await open(page, `scenario=resident&lang=${lang}`);
    await card(page, 'Aster 35B-A3B').getByRole('button', { name: words.menu('Aster 35B-A3B') }).click();

    const item = page.getByRole('menuitem', { name: new RegExp(words.item) });
    await expect(item).toHaveAttribute('aria-disabled', 'true');
    await expect(item).toContainText(words.reason);
    await settled(page);
    await page.screenshot({ path: shotPath('model-remove', 'menu-loaded', `dark-${lang}`) });
    await item.click({ force: true });
    await expect(dialog(page)).toHaveCount(0);
    expect(await calls(page)).not.toContain('dispatch remove_model');
  });
}

test('a model that is free shows the entry enabled in the menu of the list as well', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en&view=list');
  const row = page.locator('table').getByRole('row').filter({ has: page.getByRole('button', { name: 'Borealis 27B', exact: true }) });
  await row.getByRole('button', { name: 'More actions for Borealis 27B' }).click();
  const item = page.getByRole('menuitem', { name: 'Remove…' });
  await expect(item).not.toHaveAttribute('aria-disabled', 'true');
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await page.screenshot({ path: shotPath('model-remove', 'menu-list', 'dark-en') });
  await item.click();
  await expect(dialog(page).getByRole('heading', { name: 'Remove Borealis 27B?' })).toBeVisible();
  await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();
  await expect(page.locator('table').getByRole('row').filter({ has: page.getByRole('cell') })).toHaveCount(7);
});

test('a removal the service refuses stays in the dialog with its words, and the model stays in the list', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en');
  await refuseNext(page, 'The catalog is read-only.', 'job');
  await card(page, 'Borealis 27B').getByRole('button', { name: 'More actions for Borealis 27B' }).click();
  await page.getByRole('menuitem', { name: /Remove…/ }).click();
  await dialog(page).getByRole('button', { name: 'Remove', exact: true }).click();

  await expect(dialog(page)).toContainText('The model was not removed: The catalog is read-only.');
  await expect(dialog(page).getByRole('button', { name: 'Remove', exact: true })).toBeEnabled();
  // The page behind a modal dialog is hidden from the accessibility tree: look at the list once it is closed.
  await dialog(page).getByRole('button', { name: 'Cancel', exact: true }).click();
  await expect(dialog(page)).toHaveCount(0);
  await expect(card(page, 'Borealis 27B')).toHaveCount(1);
  await expect(cards(page)).toHaveCount(8);
});

for (const lang of ['en', 'de'] as const) {
  test(`the dialog says the picture reader goes with the model file, only for a row that names one (${lang})`, async ({ page }) => {
    const words = WORDS[lang];
    const said = lang === 'en' ? 'Its picture reader goes with it, unless another model uses it too.' : 'Sein Bildleser wird mit gelöscht, es sei denn, ein anderes Modell nutzt ihn ebenfalls.';
    // The row of `vision=on` has its reader on this PC and names it.
    await open(page, `scenario=ready&lang=${lang}&vision=on`);
    await card(page, 'Aster 35B-A3B').getByRole('button', { name: words.menu('Aster 35B-A3B') }).click();
    await page.getByRole('menuitem', { name: words.item }).click();
    await expect(dialog(page).getByText(said)).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath('model-remove', 'dialog-reader', `dark-${lang}`) });
    await dialog(page).getByRole('button', { name: words.cancel, exact: true }).click();
    // A row that names none has nothing to say of it.
    await card(page, 'Dune Scout 17B-16E').getByRole('button', { name: words.menu('Dune Scout 17B-16E') }).click();
    await page.getByRole('menuitem', { name: words.item }).click();
    await expect(dialog(page).getByRole('checkbox')).toBeVisible();
    await expect(dialog(page).getByText(said)).toHaveCount(0);
  });
}
