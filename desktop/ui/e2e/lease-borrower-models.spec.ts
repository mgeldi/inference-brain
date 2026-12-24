import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled } from './helpers.ts';

// LB2: the GPU is lent to a coordinator and none of the daemon's own models is loaded, while the
// daemon's transition record still names the model last asked for (Aster 35B-A3B). The Models
// screen, the model page, the model picker and the requests card read that model as what it is, a
// model that is not loaded: never "lent", "paused" or "running". The review pictures go to
// `target/agent/shots/lb2-*.png`. (The row of a model that was loaded when the lease began keeps its
// lent wording; no scenario holds both, so `borrowerRows.test.ts` pins that.)

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

type Lang = 'en' | 'de';

async function open(page: Page, lang: Lang, hash: string, scenario = 'borrower'): Promise<void> {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=${lang}#/${hash}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await settled(page);
}

const cards = (page: Page): Locator => page.getByRole('main').getByRole('list').getByRole('listitem');
const card = (page: Page, name: string): Locator => cards(page).filter({ has: page.getByRole('heading', { name }) });
const rows = (page: Page): Locator => page.locator('table').getByRole('row').filter({ has: page.getByRole('cell') });
const row = (page: Page, name: string): Locator => rows(page).filter({ hasText: name });

/** What a row that is lent, paused or running would say, in either language. */
const LENT_WORDS = /GPU lent|GPU verliehen|paused|pausiert|Running|Läuft|Ready|Bereit/;

const WORDS = {
  en: { stopped: 'Stopped', notLoaded: 'Not loaded', load: /^Load/, lent: 'GPU lent', emptyRequests: 'No model is loaded. Requests appear here once one is.' },
  de: { stopped: 'Gestoppt', notLoaded: 'Nicht geladen', load: /^Laden/, lent: 'GPU verliehen', emptyRequests: 'Es ist kein Modell geladen. Anfragen erscheinen hier, sobald eines läuft.' },
} as const satisfies Record<Lang, Record<string, string | RegExp>>;

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`a borrower that holds the card, on the screens of the models, in ${lang}`, () => {
    test('the Models screen draws the model last asked for as a model that is not loaded', async ({ page }) => {
      await open(page, lang, 'models');

      const aster = card(page, 'Aster 35B-A3B');
      await expect(aster).toHaveCount(1);
      await expect(aster).not.toContainText(LENT_WORDS);
      await expect(aster).toContainText(words.stopped);
      // The same state words as a model nobody asked for.
      await expect(card(page, 'Borealis 27B')).toContainText(words.stopped);
      await expect(aster.getByRole('button', { name: words.load })).toBeEnabled();
      // No card of the screen says it is lent.
      await expect(page.getByRole('main')).not.toContainText(words.lent);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);

      await page.screenshot({ path: shot(`lb2-models-${lang}`) });
    });

    test('the list view says the same', async ({ page }) => {
      await page.goto(`/?scenario=borrower&theme=dark&lang=${lang}&view=list#/models`);
      await ready(page);
      await settled(page);

      const aster = row(page, 'Aster 35B-A3B');
      await expect(aster).toHaveCount(1);
      await expect(aster).not.toContainText(LENT_WORDS);
      await expect(aster).toContainText(words.stopped);
      await expect(aster.getByRole('button', { name: words.load })).toBeEnabled();

      await page.screenshot({ path: shot(`lb2-models-list-${lang}`) });
    });

    test('the model page says the model is not loaded, and offers its start', async ({ page }) => {
      await open(page, lang, 'models/aster-35b-a3b');

      const head = page.locator('main h1').locator('xpath=..');
      await expect(page.locator('main h1')).toHaveText('Aster 35B-A3B');
      await expect(head).toContainText(words.notLoaded);
      await expect(head).not.toContainText(LENT_WORDS);
      // Not "unload": the model does not run, so the head has nothing to take down.
      await expect(page.getByRole('main').getByRole('button', { name: /^(Unload|Entladen)/ })).toHaveCount(0);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);

      await page.screenshot({ path: shot(`lb2-model-page-${lang}`) });
    });

    test('the activity page lists no endpoint of the model last asked for', async ({ page }) => {
      await open(page, lang, 'activity');

      const requests = page.locator('[aria-labelledby="activity-requests"]');
      await expect(requests).toContainText(words.emptyRequests);
      await expect(requests).not.toContainText('Aster');
      await expect(page.locator('[data-endpoint="main"]')).toHaveCount(0);

      await page.screenshot({ path: shot(`lb2-activity-${lang}`) });
    });
  });
}

test.describe('the borrower\'s own words stay', () => {
  test('the start page still names the lease and the last request apart', async ({ page }) => {
    await open(page, 'en', '');

    await expect(page.locator('main h1')).toHaveText('GPU lent to voice-agent');
    await expect(page.locator('[data-head-secondary]')).toHaveText('Last requested: Aster 35B-A3B · not loaded');
    await expect(page.getByRole('region', { name: 'Memory' })).not.toContainText('Saved memory of Aster');
  });

  test('a lease that restores the model keeps it lent on the Models screen', async ({ page }) => {
    // The lease names the model it restores (`status.lease.restores`): that model is the daemon's,
    // paused for the lease, and its card says so.
    await open(page, 'en', 'models', 'lease');

    await expect(card(page, 'Aster 35B-A3B')).toContainText(LENT_WORDS);
  });
});
