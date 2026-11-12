import { expect, test, type Page } from '@playwright/test';

import { ready } from './helpers.ts';

// The Models screen of the owner's Windows PC after "Set up and start" (`windows`): the documents are
// the ones the installed daemon serves there. The fixtures served nicer data than that daemon, and the
// installed app showed grey "not rated" cards, the engines' raw ids, a file name as a model's name, no
// suggestions under "Suitable for this PC" and a "Tight" warning while its own model filled the card.

async function open(page: Page, lang = 'de'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=windows&lang=${lang}&mode=simple&theme=dark#/models`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
}

const NBSP = ' ';

const cards = (page: Page) => page.getByRole('main').getByRole('list').getByRole('listitem');

test('every card is rated, names its engine and a readable name', async ({ page }) => {
  await open(page);
  const list = cards(page);
  await expect(list).toHaveCount(2);
  await expect(page.getByRole('main')).not.toContainText('Noch nicht bewertet');
  const swift = list.filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  await expect(swift).toContainText('Nutzt auch Arbeitsspeicher');
  await expect(swift).toContainText('Strata');
  const qwen = list.filter({ has: page.getByRole('heading', { name: 'Qwen3.5-2B', exact: true }) });
  await expect(qwen).toContainText('Passt auf die Grafikkarte');
  await expect(qwen).toContainText('llama.cpp');
  await expect(page.getByRole('main')).not.toContainText('llama-cpp');
});

test('the recommendation fills "Suitable for this PC" without the models that are here', async ({ page }) => {
  await open(page);
  const table = page.getByRole('table', { name: 'Empfehlungen für diesen PC' });
  await expect(table).toBeVisible();
  await expect(page.getByText('Noch keine getesteten Vorschläge verfügbar.')).toHaveCount(0);
  const names = await table.locator('[data-slot="suggestion-name"]').allTextContents();
  expect(names.length).toBeGreaterThan(0);
  expect(names).not.toContain('Swift 1.5 IQ3_S');
  expect(names).not.toContain('Qwen3.5 2B');
});

test('the sidebar does not call the card tight while its own model fills it', async ({ page }) => {
  await open(page);
  const meter = page.locator('[data-meter="resources"]');
  await expect(meter).toBeVisible();
  await expect(meter).not.toContainText('Knapp');
});

test('"Set up" of a suggestion opens the setup on that pair and starts nothing yet', async ({ page }) => {
  // WIN-115: the row started an 87 GB download at once, with no size, no progress and no cancel. It
  // leads into the setup's own step, which shows the size and the time first and then the progress.
  await open(page);
  const table = page.getByRole('table', { name: 'Empfehlungen für diesen PC' });
  const button = table.getByRole('button', { name: /einrichten$/ }).first();
  const label = (await button.getAttribute('aria-label'))?.replace(/ einrichten$/, '') ?? '';
  expect(label).not.toBe('');
  await button.click();
  await expect(page).toHaveURL(/#\/wizard$/);
  await expect(page.getByRole('radio', { checked: true }).filter({ hasText: label })).toHaveCount(1);
  await expect(page.getByRole('heading', { name: /wird eingerichtet/ })).toHaveCount(0);
});

test('the sidebar names no model part its bars cannot show', async ({ page }) => {
  // WIN-114: on Windows the driver names no memory of the model's process, so the bars are grey; the
  // legend promised a blue "Model" part that never came.
  await open(page);
  const meter = page.locator('[data-meter="resources"]');
  await expect(meter.locator('[data-meter-legend-unattributed]')).toHaveText('Belegt');
  await expect(meter.locator('[data-meter-legend-unattributed]')).not.toContainText('Modell');
});

test('the model page says "Grafikkarte" in the simple view and cuts no label of its memory', async ({ page }) => {
  // WIN-109: "GPU · 31,8 GB" and "Andere Ap…" on the page of the running Swift. The card's use is the
  // model's as much as anyone's there (WIN-116), so the part reads "Belegt", not "Andere Apps".
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/strata-swift-1-5-iq3-s');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).toContainText('Grafikkarte · ');
  await expect(main).not.toContainText('GPU · ');
  const inUse = main.getByText('Belegt', { exact: true }).first();
  await expect(inUse).toBeVisible();
  expect(await inUse.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
  await expect(main.getByText('Andere Apps', { exact: true })).toHaveCount(0);
});

test('the model card and the model page say one need, and the page names what is in use', async ({ page }) => {
  // WIN-116: the running Swift read 31,4 + 46,8 GB on its card and "0,0 / Noch nicht zu sagen" on its
  // page (the recommendation's figure follows the same rule, `wizard-recommend.spec.ts`). The page now
  // says the need the card says, and what the card has in use, each named.
  await open(page);
  const swift = cards(page).filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  const bar = (await swift.getByRole('img').first().getAttribute('aria-label')) ?? '';
  const [, gpu = '', ram = ''] = /^([\d,]+)\sGB auf der Grafikkarte, ([\d,]+)\sGB im Arbeitsspeicher$/.exec(bar) ?? [];
  expect(gpu, bar).not.toBe('');
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/strata-swift-1-5-iq3-s');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main).toContainText(`Braucht etwa ${gpu}${NBSP}GB auf der Grafikkarte und ${ram}${NBSP}GB im Arbeitsspeicher`);
  await expect(main).toContainText('Belegt gerade');
  await expect(main).not.toContainText('Noch nicht zu sagen');
});

test('a speed of one short answer is not shown; the measurement on the same hardware is, in both modes', async ({ page }) => {
  // WIN-119: the expert card said "Noch nicht gemessen" beside a measurement of 117.7 tokens/s, and
  // the simple card said "Etwa 118 Tokens pro Sekunde" of one session of 627 tokens.
  const swift = () => cards(page).filter({ has: page.getByRole('heading', { name: 'Swift 1.5 IQ3_S' }) });
  for (const mode of ['simple', 'expert']) {
    await page.goto(`/?scenario=windows&lang=de&mode=${mode}&theme=dark#/models`);
    await ready(page);
    await expect(swift()).toContainText('Tokens/s · gemessen auf gleicher Hardware');
    await expect(swift()).not.toContainText('Noch nicht gemessen');
    await expect(swift()).not.toContainText('Tokens pro Sekunde');
  }
});

test('another model is judged against the card without the running model, which a switch unloads', async ({ page }) => {
  // WIN-122: a 16.5 GB model read "Knapp · jetzt 1,5 GB frei" while Swift ran, its memory counted as
  // other programs'.
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/models/qwen3-5-2b-q4-k-m');
  await ready(page);
  const main = page.getByRole('main');
  await expect(main.getByText('Passt', { exact: true }).first()).toBeVisible();
  await expect(main).not.toContainText('Knapp');
});

test('the card in use has one name on the start page, the sidebar and the model page', async ({ page }) => {
  // WIN-126: the same 30 GB read "Belegt" in the sidebar, "Nicht zugeordnet" on the start page and
  // "Andere Apps" on the model page.
  await page.goto('/?scenario=windows&lang=de&mode=simple&theme=dark#/');
  await ready(page);
  await expect(page.getByRole('main')).not.toContainText('Nicht zugeordnet');
  await expect(page.getByRole('main').getByText('Belegt', { exact: true }).first()).toBeVisible();
});
