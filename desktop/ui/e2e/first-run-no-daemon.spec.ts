import { expect, test, type Page } from '@playwright/test';

import { calls, overflow, playScenario, push, ready, shotPath, watch } from './helpers.ts';

// The first run on a machine with no daemon, at every step of the setup. By design no daemon runs
// until the catalog holds its first model (the core starts one by itself then, and the waits of the
// wizard for it end): the window has connection `gone`, no
// dashboard, and a product that goes from "no catalog file" (`missing`) to "the engine is in a
// catalog with no model" (`engine-only`) to "a model is added" (`model-added`). The setup page must
// open its step at once, never sit on skeletons, and carry no "lost contact" banner. The states are
// built from the `daemon-gone` scenario (gone, no dashboard) with the product of each point of the
// setup: the fixture needs no scenario of its own for them.

interface Probe {
  productSnapshot(): Promise<Record<string, unknown> & { catalog: Record<string, unknown>; paths: { catalog: string } }>;
}

type Shape = 'missing' | 'engine-only' | 'model-added';

const heading = (page: Page) => page.getByRole('heading', { level: 1 });
const banner = (page: Page) => page.getByRole('region', { name: /background service|Hintergrunddienst/ });
const back = (page: Page) => page.locator('footer').getByRole('button').first();
const here = (page: Page) => page.locator('[aria-current="step"]');

/**
 * Opens the fixture at the daemon that does not answer, tells the window what the product holds at
 * `shape` (before the wizard is drawn: it decides where to start once), and then opens `route`.
 */
async function openFirstRun(page: Page, shape: Shape = 'missing', query = 'lang=en', route = '#/wizard'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=daemon-gone&${query}&theme=dark#/`);
  await ready(page);
  const product = await page.evaluate(async (at) => {
    const probe = Reflect.get(window, 'ibFixture') as Probe;
    const snapshot = await probe.productSnapshot();
    const noModel = { toml: '', settings: {}, models: [], configured: false };
    if (at === 'model-added') return snapshot;
    if (at === 'engine-only') return { ...snapshot, catalog: noModel, jobs: [] };
    return { ...snapshot, runtimes: [], catalog: noModel, catalog_state: { state: 'missing', path: snapshot.paths.catalog }, jobs: [] };
  }, shape);
  await push(page, { kind: 'product', snapshot: product });
  await page.evaluate((to) => {
    window.location.hash = to;
  }, route);
}

test.describe('the first run without a daemon', () => {
  test('opens the recommendation at once, with no skeletons and no banner', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await openFirstRun(page);

    await expect(heading(page)).toHaveText('Recommended for this PC');
    await expect(here(page)).toContainText('Recommendation');
    await expect(page.getByLabel('Checking this PC')).toHaveCount(0);
    await expect(banner(page)).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('first-run', 'wizard', 'no-daemon-dark-en') });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test('says the same in German, and keeps the banner away from every page while the catalog is missing', async ({ page }) => {
    await openFirstRun(page, 'missing', 'lang=de');

    await expect(here(page)).toContainText('Empfehlung');
    await expect(banner(page)).toHaveCount(0);
    await page.evaluate(() => {
      window.location.hash = '#/settings';
    });
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(banner(page)).toHaveCount(0);
  });

  test('walks the steps the engine step has left, each without a banner, on a catalog with an engine and no model', async ({ page }) => {
    // The library has no recommendation here (`pairs=off`): the model step is where it resumes.
    await openFirstRun(page, 'engine-only', 'lang=en&pairs=off');

    // it resumes at the model step: the engine is in a catalog that is there
    await expect(here(page)).toContainText('Model');
    await expect(banner(page)).toHaveCount(0);
    await expect(page.getByLabel('Checking this PC')).toHaveCount(0);
    await page.screenshot({ path: shotPath('first-run', 'wizard', 'model-step-no-daemon-dark-en') });

    await back(page).click();
    await expect(here(page)).toContainText('Engine');
    await expect(banner(page)).toHaveCount(0);

    // the recommendation is a step between the check and the engine, whether or not the library has anything to recommend
    await back(page).click();
    await expect(here(page)).toContainText('Recommendation');
    await expect(banner(page)).toHaveCount(0);

    await back(page).click();
    await expect(here(page)).toContainText('Check this PC');
    await expect(banner(page)).toHaveCount(0);
  });

  test('resumes at the recommendation when the library has one, without a banner, and Back leads to the check', async ({ page }) => {
    await openFirstRun(page, 'engine-only');

    // the engine is in a catalog that is there and no model is: the setup goes on at the recommendation
    await expect(here(page)).toContainText('Recommendation');
    await expect(banner(page)).toHaveCount(0);
    await expect(page.getByLabel('Checking this PC')).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.screenshot({ path: shotPath('first-run', 'wizard', 'recommendation-no-daemon-dark-en') });

    await back(page).click();
    await expect(here(page)).toContainText('Check this PC');
    await expect(banner(page)).toHaveCount(0);
  });

  test('keeps the banner away at the memory step, where the model is added and the daemon is not started yet', async ({ page }) => {
    await openFirstRun(page, 'model-added');

    await expect(here(page)).toContainText('Memory and speed');
    await expect(banner(page)).toHaveCount(0);
    await expect(page.getByLabel('Checking this PC')).toHaveCount(0);

    // outside the wizard the same product and the same silence are a daemon that should be there
    await page.evaluate(() => {
      window.location.hash = '#/';
    });
    await expect(banner(page)).toBeVisible();
  });

  test('the start page offers the setup, not a start of the service, while no daemon runs for a pending setup', async ({ page }) => {
    await openFirstRun(page, 'engine-only', 'lang=en', '#/');

    await expect(page.getByRole('button', { name: 'Set up' }).first()).toBeVisible();
    await expect(page.getByRole('button', { name: 'Start again' })).toHaveCount(0);
    await expect(banner(page)).toHaveCount(0);
  });

  test('says a daemon that answered and then died while the model loads, and offers the start again', async ({ page }) => {
    await page.goto('/?scenario=loading&lang=en&theme=dark#/wizard');
    await ready(page);
    // A load with no setup job opens at the end (WIN-260); the loading step is one press back.
    await page.getByRole('navigation', { name: 'Setup steps' }).getByRole('button', { name: /Loading/ }).click();
    await expect(here(page)).toContainText('Loading');
    await expect(banner(page)).toHaveCount(0);

    await push(page, { kind: 'connection', state: 'gone' });

    await expect(banner(page)).toBeVisible();
    await expect(page.getByRole('main').getByRole('alert')).toContainText('The background service stopped while the model was loading.');
    await expect(page.getByRole('main').getByRole('button', { name: 'Try again' })).toBeVisible();
  });

  test('does not wait for ever for the row of a model that was added: it says so, and offers to try again', async ({ page }) => {
    await page.clock.install();
    await openFirstRun(page, 'engine-only', 'lang=en&pairs=off');
    await expect(here(page)).toContainText('Model');

    // the file is in the catalog, and the background service has not listed it
    await page.getByRole('button', { name: 'Choose a file' }).click();
    await expect(page.getByText('The model is being added to the list')).toBeVisible();
    const failure = page.getByRole('alert').filter({ hasText: 'has not listed it yet' });
    await expect(failure).toHaveCount(0);

    await page.clock.fastForward(21_000);
    await expect(failure).toBeVisible();
    await expect(failure).toContainText('It starts by itself and normally needs a few seconds.');
    await page.screenshot({ path: shotPath('first-run', 'wizard', 'model-step-waited-dark-en') });

    await failure.getByRole('button', { name: 'Try again' }).click();
    await page.clock.fastForward(2_000);
    expect(await calls(page)).toContain('daemon.start');
    // the wait began again: the words are gone, and the service now runs (the fixture's start brought
    // it back) and still does not list the row, which the words say instead of "it starts by itself"
    await expect(failure).toHaveCount(0);
    await page.clock.fastForward(21_000);
    const unlisted = page.getByRole('alert').filter({ hasText: 'does not list it' });
    await expect(unlisted).toBeVisible();
    await expect(unlisted).not.toContainText('starts by itself');
  });

  test('does not wait for ever at the memory step for a service that does not answer', async ({ page }) => {
    await page.clock.install();
    await openFirstRun(page, 'model-added');
    await expect(here(page)).toContainText('Memory and speed');
    await expect(page.locator('main [aria-busy="true"]')).toHaveCount(1);

    await page.clock.fastForward(21_000);

    const failure = page.getByRole('alert').filter({ hasText: 'has not answered yet' });
    await expect(failure).toBeVisible();
    await expect(page.locator('main [aria-busy="true"]')).toHaveCount(0);
    await expect(failure.getByRole('button', { name: 'Try again' })).toBeVisible();
  });

  test('says the same in German', async ({ page }) => {
    await page.clock.install();
    await openFirstRun(page, 'engine-only', 'lang=de&pairs=off');
    await page.getByRole('button', { name: 'Datei wählen' }).click();
    await page.clock.fastForward(21_000);

    const failure = page.getByRole('alert').filter({ hasText: 'zeigt es noch nicht an' });
    await expect(failure).toBeVisible();
    await expect(failure.getByRole('button', { name: 'Erneut versuchen' })).toBeVisible();
  });

  test('still tells a daemon that should be there and is not, once the setup is done', async ({ page }) => {
    await page.goto('/?scenario=daemon-gone&lang=en&theme=dark#/');
    await ready(page);

    await expect(banner(page)).toBeVisible();
  });

  test('does not wait forever for a state it cannot learn: after a few seconds it opens at what the product says', async ({ page }) => {
    await page.clock.install();
    await page.goto('/?scenario=daemon-gone&lang=en&theme=dark#/');
    await ready(page);
    // a daemon that is not gone, and has shown no dashboard: neither known nor absent
    await push(page, { kind: 'connection', state: 'lost' });
    await page.evaluate(() => {
      window.location.hash = '#/wizard';
    });
    const waiting = page.getByLabel('Checking this PC');
    await expect(waiting).toBeVisible();

    // the wizard waits four seconds for the state of the daemon (`START_WAIT_MS`), no more
    await page.clock.fastForward(6000);

    await expect(waiting).toHaveCount(0);
    await expect(heading(page)).toBeVisible();
    await expect(here(page)).toContainText('Memory and speed');

    // the daemon answers after all, and nobody has moved yet: the person is placed again
    await playScenario(page, 'ready');
    await expect(here(page)).toContainText('Done');
  });
});
