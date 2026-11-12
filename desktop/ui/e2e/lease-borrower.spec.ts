import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled } from './helpers.ts';

// LB1: the GPU is lent to a coordinator whose children hold the memory (an engine started through a
// launcher, a speech process), none of the daemon's own models is loaded, and the daemon's
// transition record still names the model last asked for. The start page says the lease first, shows
// that model apart as "not loaded", and books what the borrower's processes hold as the loan, not as
// "Other apps". The card of the sidebar says the same. The review pictures go to
// `target/agent/shots/lb1-*.png`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');

function shot(name: string): string {
  mkdirSync(SHOTS, { recursive: true });
  return resolve(SHOTS, `${name}.png`);
}

type Lang = 'en' | 'de';

async function open(page: Page, scenario: string, lang: Lang): Promise<void> {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=${scenario}&theme=dark&lang=${lang}#/`);
  await ready(page);
  await settled(page);
}

const memory = (page: Page): Locator => page.getByRole('region', { name: /^(Memory|Speicher)$/ });
const card = (page: Page): Locator => page.getByRole('complementary').getByRole('link', { name: /./ }).last();
const headline = (page: Page): Locator => page.locator('main h1');
const secondary = (page: Page): Locator => page.locator('[data-head-secondary]');

const WORDS = {
  en: {
    title: 'GPU lent to voice-agent',
    state: 'GPU lent',
    secondary: 'Last requested: Aster 35B-A3B · not loaded',
    loan: 'voice-agent (loan)',
    others: 'Other apps',
    action: 'Take GPU back',
  },
  de: {
    title: 'GPU an voice-agent verliehen',
    state: 'GPU verliehen',
    secondary: 'Zuletzt angefordert: Aster 35B-A3B · nicht geladen',
    loan: 'voice-agent (Ausleihe)',
    others: 'Andere Apps',
    action: 'GPU zurückholen',
  },
} as const satisfies Record<Lang, Record<string, string>>;

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`a borrower that holds the card, in ${lang}`, () => {
    test('says the lease first and the model last asked for apart, as not loaded', async ({ page }) => {
      await open(page, 'borrower', lang);

      await expect(headline(page)).toHaveCount(1);
      await expect(headline(page)).toHaveText(words.title);
      await expect(secondary(page)).toHaveText(words.secondary);
      await expect(page.getByRole('button', { name: words.action })).toBeVisible();
      // The model of the transition record is nowhere a title, a state or a running row.
      await expect(page.locator('main h1', { hasText: 'Aster' })).toHaveCount(0);
      await expect(page.locator('[data-strip-name]')).toHaveCount(0);
      await expect(page.getByRole('region', { name: /^(Running model|Laufendes Modell)$/ })).toHaveCount(0);

      await page.screenshot({ path: shot(`lb1-head-${lang}`) });
    });

    test('books the engine and the speech process of the borrower as its loan, not as other apps', async ({ page }) => {
      await open(page, 'borrower', lang);

      const legend = memory(page);
      await expect(legend).toContainText(words.loan);
      await expect(legend).toContainText(words.others);
      // 21268 + 5686 MiB is 26.3 GB; the desktop's own three processes are 1.0 GB.
      const loan = legend.getByText(words.loan, { exact: true });
      await expect(loan.locator('xpath=..')).toContainText(lang === 'en' ? '26.3' : '26,3');
      const others = legend.getByText(words.others, { exact: true });
      await expect(others.locator('xpath=..')).toContainText(lang === 'en' ? '1.0' : '1,0');

      await memory(page).scrollIntoViewIfNeeded();
      await page.screenshot({ path: shot(`lb1-memory-${lang}`) });
    });

    test('has the same lease and the same last-requested model on the card of the sidebar', async ({ page }) => {
      await open(page, 'borrower', lang);

      const sidebar = page.getByRole('complementary');
      await expect(sidebar).toContainText(words.title);
      await expect(sidebar).toContainText(words.secondary);
      await expect(card(page)).toContainText(words.title);
    });

    test('has no overflow and no serious accessibility violation', async ({ page }) => {
      await open(page, 'borrower', lang);

      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await page.setViewportSize({ width: 800, height: 520 });
      await settled(page);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
    });
  });
}

test.describe('a page with nothing lent', () => {
  test('keeps the model as the name of the page and adds no line about a last request', async ({ page }) => {
    // The lease with the daemon's own model loaded beside it is pinned in `borrower.test.ts`: no
    // scenario holds both, and the fixture daemon cannot be given a second one mid-test.
    await open(page, 'ready', 'en');

    await expect(headline(page)).toHaveText('Swift 1.5 IQ3_S');
    await expect(secondary(page)).toHaveCount(0);
  });
});

test.describe('the daemon\'s lease that is its holder\'s own process', () => {
  test('keeps the paused model as the head when the lease restores it, and the holder\'s process is the loan', async ({ page }) => {
    // The lease began with the model loaded and names it to restore (`status.lease.restores`): the
    // model comes back, so it keeps the head and no "last requested" line stands under it.
    await open(page, 'lease', 'en');

    await expect(headline(page)).toHaveText('Aster 35B-A3B');
    await expect(secondary(page)).toHaveCount(0);
    await expect(memory(page)).toContainText('render-job (loan)');
  });
});
