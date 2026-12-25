import { expect, test, type Locator, type Page } from '@playwright/test';

import { LANGS, THEMES } from '../src/api/fixtureOptions.ts';
import { overflow, ready, refuseNext, seriousViolations, settled, watch } from './helpers.ts';

// The model page, Expert view: the name of the model and the names an app sends for it (UI4). They
// are two text rows of their own card, staged like every other edit and saved by the bar; a name for
// apps that the catalog would refuse is named under the field before anything is sent, and what the
// daemon refuses anyway lands in the bar in its own words.

type Theme = (typeof THEMES)[number];

const MODEL = 'aster-35b-a3b';
/** What the fixture's catalog has for the model that runs in the `ready` scenario. */
const SAVED_NAME = 'Aster 35B-A3B';

async function open(page: Page, query: string, theme: Theme = 'dark'): Promise<void> {
  await page.emulateMedia({ colorScheme: theme });
  await page.goto(`/?${query}&theme=${theme}&mode=expert#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(page.locator('#md-identity')).toBeVisible();
}

const bar = (page: Page): Locator => page.locator('#md-bar');
const applyButton = (page: Page): Locator => bar(page).getByRole('button').last();
const discardButton = (page: Page): Locator => bar(page).getByRole('button').first();
const card = (page: Page): Locator => page.locator('#md-identity');
const nameField = (page: Page, name = 'Name'): Locator => card(page).getByRole('textbox', { name, exact: true });
const aliasField = (page: Page, name = 'Name for apps'): Locator => card(page).getByRole('textbox', { name, exact: true });
const toasts = (page: Page): Locator => page.getByRole('region', { name: /Notifications|Benachrichtigungen/ }).getByRole('listitem');

/** Sends everything the page dispatches to `window.sent`, so that a test reads the action as it went out. */
async function record(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'sent', sent);
    const original = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return original(action);
    };
  });
}

function sent(page: Page): Promise<{ action: string; command?: { action: string }; key?: string; fields?: Record<string, unknown> }[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'sent') as { action: string }[])]);
}

async function edits(page: Page): Promise<{ key?: string; fields?: Record<string, unknown> }[]> {
  return (await sent(page)).filter((action) => action.action === 'edit_model');
}

test.describe('the name', () => {
  test('is the saved one under its label, and a new one is staged, named in the bar and saved without a restart', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await expect(nameField(page)).toHaveValue(SAVED_NAME);
    await expect(card(page)).toContainText('Shown in the window. Left empty, the key aster-35b-a3b is shown.');
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(SAVED_NAME);
    await expect(applyButton(page)).toBeDisabled();

    await nameField(page).fill('Aster Chat');
    await expect(bar(page)).toContainText('Name → Aster Chat');
    // A name is no launch setting: the running model is not restarted for it.
    await expect(bar(page)).toContainText('shown at once, no restart needed');
    await expect(applyButton(page)).toHaveText('Save');
    await expect(applyButton(page)).toBeEnabled();
    expect(await edits(page)).toEqual([]);

    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Name saved' })).toBeVisible();
    await expect(toasts(page).filter({ hasText: 'is called that from now on' })).toBeVisible();
    expect(await edits(page)).toEqual([{ action: 'edit_model', key: MODEL, fields: { display_name: 'Aster Chat' } }]);
    expect((await sent(page)).filter((action) => action.action === 'control' || action.command !== undefined)).toEqual([]);
    // The page, the list and the field all say the new name.
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Aster Chat');
    await expect(nameField(page)).toHaveValue('Aster Chat');
    await expect(bar(page)).toContainText('Running with these settings');
    await expect(applyButton(page)).toBeDisabled();
  });

  test('a new name shows in the list of models and beside the running model', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await nameField(page).fill('Aster Chat');
    await applyButton(page).click();
    await expect(page.getByRole('heading', { level: 1 })).toHaveText('Aster Chat');
    // The app's own link, not a reload: the fixture keeps what was saved for the life of the page.
    await page.getByRole('link', { name: /^Models/ }).first().click();
    await expect(page.getByRole('main').getByRole('button', { name: /Aster Chat/ }).first()).toBeVisible();
    // The model that runs is named by it in the sidebar, too.
    await expect(page.getByRole('complementary').getByText('Aster Chat')).toBeVisible();
  });

  test('left empty, it falls back to the key, and the same name as saved is no change', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await nameField(page).fill(`  ${SAVED_NAME}  `);
    await expect(applyButton(page)).toBeDisabled();
    await expect(bar(page)).toContainText('Running with these settings');
    await nameField(page).fill('');
    await expect(bar(page)).toContainText('Name → aster-35b-a3b');
    await expect(applyButton(page)).toBeEnabled();
  });

  test('Discard takes the typed names back', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await nameField(page).fill('Something else');
    await aliasField(page).fill('something-else');
    await expect(bar(page)).toContainText('Name → Something else');
    await discardButton(page).click();
    await expect(nameField(page)).toHaveValue(SAVED_NAME);
    await expect(aliasField(page)).toHaveValue(MODEL);
    await expect(bar(page)).toContainText('Running with these settings');
  });
});

test.describe('the name for apps', () => {
  test('is the saved one, and a new one is applied with the restart that a launch name needs', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await expect(aliasField(page)).toHaveValue(MODEL);
    await expect(card(page)).toContainText('The model id an app sends.');
    await aliasField(page).fill(' aster-chat , aster-35b-a3b ');
    await expect(bar(page)).toContainText('Name for apps → aster-chat,aster-35b-a3b');
    await expect(bar(page)).toContainText('restart about');
    await expect(applyButton(page)).toHaveText('Apply and restart');
    await applyButton(page).click();
    await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible({ timeout: 15_000 });
    expect(await edits(page)).toEqual([{ action: 'edit_model', key: MODEL, fields: { alias: 'aster-chat,aster-35b-a3b' } }]);
    await expect(aliasField(page)).toHaveValue('aster-chat,aster-35b-a3b');
  });

  test('a name another model has is refused under the field, holds the apply back and sends nothing', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await aliasField(page).fill('borealis-27b');
    await expect(aliasField(page)).toHaveAttribute('aria-invalid', 'true');
    await expect(card(page)).toContainText('“borealis-27b” already belongs to Borealis 27B. A name reaches one model only.');
    await expect(bar(page)).toContainText('an entry above is not finished');
    await expect(applyButton(page)).toBeDisabled();
    // Another model's key, the name of a role, and one name among several.
    await aliasField(page).fill('halo-e4b');
    await expect(card(page)).toContainText('already belongs to Halo E4B');
    await aliasField(page).fill('coder');
    await expect(card(page)).toContainText('“coder” is the name of a role. Choose another.');
    await aliasField(page).fill('fine, borealis-27b');
    await expect(card(page)).toContainText('“borealis-27b” already belongs to Borealis 27B');
    await expect(applyButton(page)).toBeDisabled();
    expect(await edits(page)).toEqual([]);
    // A name nobody has takes the refusal and the hold away.
    await aliasField(page).fill('fine');
    await expect(aliasField(page)).not.toHaveAttribute('aria-invalid', 'true');
    await expect(card(page)).not.toContainText('already belongs');
    await expect(applyButton(page)).toBeEnabled();
  });

  test('none at all is refused, and a valid name beside an invalid one is not saved alone', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await nameField(page).fill('Renamed');
    await aliasField(page).fill('');
    await expect(card(page)).toContainText('No name for apps. Enter at least one, or apps cannot ask for this model.');
    await expect(bar(page)).toContainText('Name → Renamed');
    await expect(bar(page)).toContainText('an entry above is not finished');
    await expect(applyButton(page)).toBeDisabled();
    expect(await edits(page)).toEqual([]);
  });

  test('a refusal of the daemon that the page cannot foresee lands in the bar in its own words, and the typed names stay', async ({ page }) => {
    await open(page, 'scenario=resident&lang=en');
    const words = 'model name collision `fresh` between `x` and `y`';
    await aliasField(page).fill('fresh');
    await nameField(page).fill('Fresh');
    await refuseNext(page, words, 'job');
    await applyButton(page).click();
    await expect(bar(page).getByRole('alert')).toContainText(`The settings were not saved: ${words}`);
    await expect(aliasField(page)).toHaveValue('fresh');
    await expect(nameField(page)).toHaveValue('Fresh');
    // Another try goes through: the refusal was scripted for the one.
    await expect(applyButton(page)).toBeEnabled();
  });
});

test('a name with a change of the launch is saved with it, and the model restarts once', async ({ page }) => {
  await open(page, 'scenario=resident&lang=en');
  await record(page);
  await nameField(page).fill('Aster Chat');
  await page.getByRole('slider').first().focus();
  await page.keyboard.press('ArrowLeft');
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
  await expect(bar(page)).toContainText('Name → Aster Chat');
  await expect(bar(page)).toContainText('restart about');
  await expect(applyButton(page)).toHaveText('Apply and restart');
  await applyButton(page).click();
  await expect(toasts(page).filter({ hasText: 'Settings applied' })).toBeVisible({ timeout: 15_000 });
  const [saved] = await edits(page);
  expect(saved?.fields).toMatchObject({ display_name: 'Aster Chat' });
  expect(Object.keys(saved?.fields ?? {}).sort()).toEqual(['context', 'display_name'].sort());
});

/** Holds every product event of the page from `hold(true)` on, as a save that takes a moment does, until `hold(false)`. */
async function holdableEvents(page: Page): Promise<(on: boolean) => Promise<void>> {
  await page.addInitScript(() => {
    type Listen = (event: { kind: string }) => void;
    const state = { on: false, held: [] as (() => void)[] };
    Reflect.set(window, 'hold', state);
    let api: { subscribe: (listen: Listen) => unknown } | undefined;
    Object.defineProperty(window, 'ibFixture', {
      configurable: true,
      get: () => api,
      set: (value: NonNullable<typeof api>) => {
        const subscribe = value.subscribe.bind(value);
        value.subscribe = (listen) =>
          subscribe((event) => {
            if (state.on && event.kind === 'product') state.held.push(() => { listen(event); });
            else listen(event);
          });
        api = value;
      },
    });
  });
  return (on) =>
    page.evaluate((next) => {
      const state = Reflect.get(window, 'hold') as { on: boolean; held: (() => void)[] };
      state.on = next;
      if (!next) for (const give of state.held.splice(0)) give();
    }, on);
}

for (const refused of [false, true]) {
  test(`leaving the page during the save still ${refused ? 'says that it was refused' : 'restarts the model'}`, async ({ page }) => {
    const hold = await holdableEvents(page);
    await open(page, 'scenario=resident&lang=en');
    await record(page);
    await page.getByRole('slider').first().focus();
    await page.keyboard.press('ArrowLeft');
    await expect(applyButton(page)).toHaveText('Apply and restart');
    if (refused) await refuseNext(page, 'no room', 'job');
    await hold(true);
    await applyButton(page).click();
    await expect.poll(async () => (await sent(page)).length).toBe(1);
    await page.evaluate(() => {
      location.hash = '#/models';
    });
    await expect(page.locator('#md-bar')).toHaveCount(0);
    await hold(false);
    await expect(page.getByRole('region', { name: /Notifications/ }).getByText(refused ? 'The settings were not saved: no room' : 'Settings applied')).toBeVisible({ timeout: 15_000 });
    expect((await sent(page)).map((action) => action.action)).toEqual(refused ? ['edit_model'] : ['edit_model', 'control']);
  });
}

for (const theme of THEMES) {
  for (const lang of LANGS) {
    test(`the names in ${theme} and ${lang}: staged, then refused; no overflow, no serious violation, no problem`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `scenario=resident&lang=${lang}`, theme);
      if (lang !== 'xx') {
        await expect(nameField(page)).toBeVisible();
        await expect(aliasField(page, lang === 'de' ? 'Name für Apps' : 'Name for apps')).toBeVisible();
      }
      await card(page).scrollIntoViewIfNeeded();
      await page.locator('#md-identity input').first().fill('A rather long name for a model that is shown in many places at once');
      await page.locator('#md-identity input').last().fill('halo-e4b');
      await expect(page.locator('#md-identity [aria-invalid="true"]')).toBeVisible();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await expect(applyButton(page)).toBeInViewport();
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('German words for the rows, the refusals and the bar', async ({ page }) => {
  await open(page, 'scenario=resident&lang=de');
  await expect(card(page)).toContainText('Wird im Fenster angezeigt. Leer: der Schlüssel aster-35b-a3b.');
  await nameField(page, 'Name').fill('Aster Chat');
  await expect(bar(page)).toContainText('Name → Aster Chat');
  await expect(bar(page)).toContainText('wird sofort angezeigt, kein Neustart nötig');
  await aliasField(page, 'Name für Apps').fill('borealis-27b');
  await expect(card(page)).toContainText('„borealis-27b“ gehört schon zu Borealis 27B. Ein Name führt nur zu einem Modell.');
  await expect(bar(page)).toContainText('eine Eingabe oben ist nicht fertig');
  await aliasField(page, 'Name für Apps').fill('coder');
  await expect(card(page)).toContainText('„coder“ ist der Name einer Rolle. Einen anderen wählen.');
});
