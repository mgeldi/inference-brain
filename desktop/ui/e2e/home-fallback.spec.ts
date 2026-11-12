import { expect, test, type Page } from '@playwright/test';

import { calls, overflow, ready, refuseNext, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The switch to the fallback model in the more-actions menu of the start page: it stands between Restart and
// the logs and names the model, is left out when no fallback is configured, is disabled once that model
// runs or while a call of the page has not answered, sends the daemon's own "fallback" action, and says a
// refusal under the row. Fixture mode only; screenshots go to target/desktop-shots/home-fallback/.
// Task FT3 drew the row of the running model: the menu hangs on that row now, holds the switch to the
// list of models where the name opens it, and no longer holds "Stop model", which became a button.

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens the start page of `scenario`. */
async function open(page: Page, scenario: string, lang: 'en' | 'de' = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=${lang}#/`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const WORDS = {
  en: { more: 'More actions', item: 'Switch to the fallback model (Gale Code 24B)', others: ['Switch model', 'Restart model', 'Open logs'], active: 'Already the running model' },
  de: { more: 'Weitere Aktionen', item: 'Zum Ersatzmodell wechseln (Gale Code 24B)', others: ['Modell wechseln', 'Modell neu starten', 'Logs öffnen'], active: 'Läuft bereits' },
} as const;

const head = (page: Page) => page.getByRole('heading', { level: 1 });
const menuItems = (page: Page) => page.getByRole('menuitem');

/** Every action the page sends from now on, in order, with its payload (the fixture only records the names). */
async function recordActions(page: Page, delayMs = 0): Promise<void> {
  await page.evaluate((delay) => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = async (action) => {
      sent.push(action);
      if (delay > 0) await new Promise((resolve) => setTimeout(resolve, delay));
      return dispatch(action);
    };
  }, delayMs);
}

const sentActions = (page: Page): Promise<unknown[]> => page.evaluate(() => [...(Reflect.get(window, 'ibSent') as unknown[])]);

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`the menu holds the switch to the fallback model between Restart and the logs (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'ready', lang);

    await page.getByRole('button', { name: words.more }).click();

    await expect(menuItems(page)).toHaveText([words.others[0], words.others[1], words.item, words.others[2]]);
    await expect(menuItems(page).nth(2)).not.toHaveAttribute('data-disabled', /.*/);
    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('home-fallback', 'menu', `dark-${lang}`) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('choosing it sends the daemon\'s fallback action and the fallback model is loaded', async ({ page }) => {
  await open(page, 'ready');
  await recordActions(page);
  await expect(head(page)).toHaveText('Swift 1.5 IQ3_S');

  await page.getByRole('button', { name: WORDS.en.more }).click();
  await menuItems(page).filter({ hasText: 'fallback model' }).click();

  expect(await sentActions(page)).toEqual([{ action: 'control', command: { action: 'fallback' } }]);
  await expect(head(page)).toHaveText('Gale Code 24B');
  await expect(page.getByRole('main').getByText('Ready')).toBeVisible({ timeout: 6000 });
  await expect(page.getByRole('alert').filter({ hasText: /\S/ })).toHaveCount(0);
});

test('once the fallback model runs, the entry is disabled and says why', async ({ page }) => {
  await open(page, 'ready');
  await page.getByRole('button', { name: WORDS.en.more }).click();
  await menuItems(page).filter({ hasText: 'fallback model' }).click();
  await expect(head(page)).toHaveText('Gale Code 24B');
  await expect(page.getByRole('main').getByText('Ready')).toBeVisible({ timeout: 6000 });
  await recordActions(page);

  await page.getByRole('button', { name: WORDS.en.more }).click();
  const entry = menuItems(page).filter({ hasText: 'fallback model' });
  await expect(entry).toHaveAttribute('aria-disabled', 'true');
  await expect(entry).toContainText(WORDS.en.active);
  await entry.click({ force: true });
  expect(await sentActions(page)).toEqual([]);
  await settled(page);
  await page.screenshot({ path: shotPath('home-fallback', 'menu-active', 'dark-en') });
});

test('while a call of the page has not answered, the entry is disabled like the buttons beside it', async ({ page }) => {
  await open(page, 'ready');
  await recordActions(page, 1500);

  // "Stop model" is the strip's own button now: pressing it leaves the page with a call running.
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await page.getByRole('button', { name: WORDS.en.more }).click();

  await expect(menuItems(page).filter({ hasText: 'fallback model' })).toHaveAttribute('aria-disabled', 'true');
  await expect(page.locator('[data-strip-name]')).toBeDisabled();
  await page.keyboard.press('Escape');

  // the call has answered: the model is stopped, and the entry can be pressed again
  await expect(page.getByRole('button', { name: 'Start model' })).toBeEnabled();
  await page.getByRole('button', { name: WORDS.en.more }).click();
  await expect(menuItems(page).filter({ hasText: 'fallback model' })).not.toHaveAttribute('aria-disabled', 'true');
});

test('no fallback configured: the entry is not there and the menu is what it was', async ({ page }) => {
  await open(page, 'ready');
  await page.evaluate(async () => {
    const api = Reflect.get(window, 'ibFixture') as {
      dashboard: () => Promise<{ status: object }>;
      push: (event: unknown) => void;
    };
    const dashboard = await api.dashboard();
    api.push({ kind: 'dashboard', dashboard: { ...dashboard, status: { ...dashboard.status, fallback_model: '' } } });
  });

  await page.getByRole('button', { name: WORDS.en.more }).click();

  await expect(menuItems(page)).toHaveText(WORDS.en.others);
});

test('nothing is set up: there is no menu at all', async ({ page }) => {
  await open(page, 'empty');

  await expect(page.getByRole('button', { name: WORDS.en.more })).toHaveCount(0);
});

test('a refusal is said under the head in the daemon\'s words, and the model stays', async ({ page }) => {
  await open(page, 'ready');
  await refuseNext(page, 'The GPU is lent to render-job.', 'job');

  await page.getByRole('button', { name: WORDS.en.more }).click();
  await menuItems(page).filter({ hasText: 'fallback model' }).click();

  await expect(page.getByRole('alert').filter({ hasText: /\S/ })).toContainText('The GPU is lent to render-job.');
  await expect(head(page)).toHaveText('Swift 1.5 IQ3_S');
  expect(await calls(page)).toContain('dispatch control');
});

test('a model that failed gets a menu with the fallback in it', async ({ page }) => {
  await open(page, 'failed');

  await page.getByRole('button', { name: WORDS.en.more }).click();

  await expect(menuItems(page)).toHaveText([WORDS.en.item]);
});

test('nothing offers it while the GPU is lent', async ({ page }) => {
  await open(page, 'lease');

  await page.getByRole('button', { name: WORDS.en.more }).click();

  await expect(menuItems(page)).toHaveText(['Open logs']);
});
