import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// What the recommendation says of images (the pair card's "Images" row and tag, `pairvision` of
// `fixturePairs.ts`) and what the setup's end says when the picture reader could not be fetched
// (`pairsetup=vision-failed`). The pairs of a model that reads images carry a picture reader, on as the
// setup turns it on where it fits. Strata's reader (865.5 MB, Swift, the top pair of the demo PC) holds no
// card memory between pictures, so Swift is on on every PC; the costs are llama.cpp's, and the examples
// use the top pair of a PC without a card, Qwen3.5 4B (reader 641.3 MB). `pairvision` puts every
// llama.cpp pair in one state:
//   on       images on, the reader is in the download (the default)
//   here     images on, the reader is already on this PC
//   memory   off at first: with the reader the memory would drop from 32K to 16K
//   room     off at first: it does not fit beside the model
//   disk     off at first: no room on the disk
// Screenshots go to target/desktop-shots/wizard-vision/recommend-<kind>-<lang>.png.

const LANGS = ['en', 'de', 'xx'] as const;
type Lang = (typeof LANGS)[number];

interface Kind {
  readonly kind: string;
  readonly tag: boolean;
  readonly en: string;
  readonly de: string;
}

const KINDS: readonly Kind[] = [
  { kind: 'on', tag: true, en: 'Reads images (Vision) · picture reader 641.3 MB, in the download', de: 'Liest Bilder (Vision) · Bildleser 641,3 MB, im Download' },
  { kind: 'here', tag: true, en: 'Reads images (Vision) · picture reader already on this PC', de: 'Liest Bilder (Vision) · Bildleser schon auf diesem PC' },
  {
    kind: 'memory',
    tag: false,
    en: 'Off at first · with the picture reader (641.3 MB) the memory would drop from 32K to 16K · can be switched on on the model’s page',
    de: 'Zunächst aus · mit dem Bildleser (641,3 MB) sänke das Gedächtnis von 32K auf 16K · auf der Modellseite einschaltbar',
  },
  {
    kind: 'room',
    tag: false,
    en: 'Off at first · the picture reader (641.3 MB) does not fit beside the model on this PC · can be switched on on the model’s page',
    de: 'Zunächst aus · der Bildleser (641,3 MB) passt auf diesem PC nicht neben das Modell · auf der Modellseite einschaltbar',
  },
  {
    kind: 'disk',
    tag: false,
    en: 'Off at first · no room on the disk for the picture reader (641.3 MB) · can be switched on on the model’s page',
    de: 'Zunächst aus · auf dem Datenträger fehlt der Platz für den Bildleser (641,3 MB) · auf der Modellseite einschaltbar',
  },
];

const footer = (page: Page): Locator => page.locator('footer');
const primary = (page: Page): Locator => footer(page).getByRole('button').last();
const heading = (page: Page): Locator => page.getByRole('heading', { level: 1 });
const tagsOf = (page: Page): Locator => page.locator('[data-tag="images"]');
const imagesRow = (page: Page): Locator => page.locator('[data-fact="images"]');

function stepNumber(page: Page): Promise<number> {
  return page.evaluate(() => {
    const item = document.querySelector('[aria-current="step"]')?.closest('li');
    return item?.parentElement === null || item === null || item === undefined ? 0 : [...item.parentElement.children].indexOf(item) + 1;
  });
}

async function open(page: Page, query: string, lang: Lang = 'en'): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=empty&lang=${lang}&theme=dark${query === '' ? '' : `&${query}`}#/wizard`);
  await ready(page);
  await expect(heading(page)).toBeVisible();
  await expect.poll(() => stepNumber(page)).toBeGreaterThan(0);
  if ((await stepNumber(page)) === 1) await primary(page).click();
  await expect.poll(() => stepNumber(page)).toBe(2);
}

for (const state of KINDS) {
  for (const lang of LANGS) {
    test(`the pair card says what the setup does with images, ${state.kind}, ${lang}`, async ({ page, baseURL }) => {
      const seen = await watch(page, baseURL ?? '');
      await open(page, `pairs=nocard&pairvision=${state.kind}`, lang);
      // The chosen (top) card has the row, with the picture reader's size; the folded ones have the tag where images are on.
      await expect(imagesRow(page)).toHaveCount(1);
      if (lang !== 'xx') await expect(imagesRow(page)).toContainText(state[lang]);
      const tags = tagsOf(page);
      if (state.tag) await expect(tags).not.toHaveCount(0);
      else await expect(tags).toHaveCount(0);
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(await seriousViolations(page)).toEqual([]);
      await settled(page);
      if (lang !== 'xx') await page.screenshot({ path: shotPath('wizard-vision', 'recommend', `${state.kind}-${lang}`) });
      await page.setViewportSize({ width: 800, height: 520 });
      await imagesRow(page).scrollIntoViewIfNeeded();
      await expect(imagesRow(page)).toBeVisible();
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      expect(seen.problems).toEqual([]);
      expect(seen.foreign).toEqual([]);
    });
  }
}

test('the demo PC puts images on for its top pair by default, with the reader in the download', async ({ page }) => {
  await open(page, '');
  await expect(imagesRow(page)).toContainText('Reads images (Vision) · picture reader 865.5 MB, in the download');
  await expect(tagsOf(page).first()).toBeVisible();
});

test('a pair that reads no images has no Images row and no tag', async ({ page }) => {
  await open(page, 'pairs=card8');
  await expect(imagesRow(page)).toHaveCount(0);
  await expect(tagsOf(page)).toHaveCount(0);
});

test('the reader is part of the download only where the setup fetches it: on, and not here or off', async ({ page }) => {
  await open(page, 'pairs=nocard&pairvision=on');
  const withReader = await page.locator('[data-fact="download"]').innerText();
  for (const kind of ['here', 'memory', 'room', 'disk']) {
    await open(page, `pairs=nocard&pairvision=${kind}`);
    expect(await page.locator('[data-fact="download"]').innerText(), kind).not.toBe(withReader);
  }
});

test('a Strata pair is on on every PC: no cost applies to it, whatever the state asked for', async ({ page }) => {
  for (const kind of ['on', 'memory', 'room', 'disk']) {
    await open(page, `pairvision=${kind}`);
    await expect(imagesRow(page), kind).toContainText('Reads images (Vision) · picture reader 865.5 MB, in the download');
    await expect(page.locator('[data-fact="download"]'), kind).toContainText('78.8');
    await expect(tagsOf(page).first(), kind).toBeVisible();
  }
  // The reader already here is no download; the model's own 78.0 GB stay.
  await open(page, 'pairvision=here');
  await expect(page.locator('[data-fact="download"]')).toContainText('78.0');
});

test('a setup whose picture reader could not be fetched ends well and says so, with what the tool said', async ({ page }) => {
  await open(page, 'pairsetup=vision-failed&pairvision=on');
  await primary(page).click();
  await expect(page.getByText('The model is ready. The picture reader could not be fetched; “Understand images” on the model’s page tries again.')).toBeVisible({ timeout: 30_000 });
  await expect(page.getByText('What the tool said:')).toBeVisible();
  await expect(page.getByText('failed its checksum', { exact: false })).toBeVisible();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  await settled(page);
  await page.screenshot({ path: shotPath('wizard-vision', 'done', 'vision-failed-en') });
});

test('the German words of that end', async ({ page }) => {
  await open(page, 'pairsetup=vision-failed&pairvision=on', 'de');
  await primary(page).click();
  await expect(page.getByText('Das Modell ist bereit. Der Bildleser ließ sich nicht laden; „Bilder verstehen“ auf der Modellseite versucht es erneut.')).toBeVisible({ timeout: 30_000 });
  await settled(page);
  await page.screenshot({ path: shotPath('wizard-vision', 'done', 'vision-failed-de') });
});

for (const lang of ['en', 'de'] as const) {
  test(`a setup whose draft layers and picture reader both failed says both, each with what the tool said (${lang})`, async ({ page }) => {
    await open(page, 'pairsetup=both-failed&pairvision=on', lang);
    await primary(page).click();
    const speedUp = lang === 'en' ? 'The speed-up (draft layers, MTP) could not be set up' : 'Die Beschleunigung (Entwurfsschichten, MTP) ließ sich nicht einrichten';
    const reader = lang === 'en' ? 'The picture reader could not be fetched; “Understand images” on the model’s page tries again.' : 'Der Bildleser ließ sich nicht laden; „Bilder verstehen“ auf der Modellseite versucht es erneut.';
    await expect(page.getByText(speedUp, { exact: false })).toBeVisible({ timeout: 30_000 });
    await expect(page.getByText(reader, { exact: false })).toBeVisible();
    await expect(page.getByText(lang === 'en' ? 'What the tool said:' : 'Meldung des Werkzeugs:')).toHaveCount(2);
    await expect(page.getByText('answered 503', { exact: false })).toBeVisible();
    await expect(page.getByText('failed its checksum', { exact: false })).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.setViewportSize({ width: 800, height: 520 });
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await page.setViewportSize({ width: 1440, height: 900 });
    await settled(page);
    await page.screenshot({ path: shotPath('wizard-vision', 'done', `both-failed-${lang}`) });
  });
}

// --- the released Edge0 folder: its picture reader runs on the processor ---------------------------------------

for (const lang of ['en', 'de'] as const) {
  test(`the Edge0 pair says what the setup does with images: on, the reader in the download, whatever the PC (${lang})`, async ({ page }) => {
    const on = lang === 'en' ? 'Reads images (Vision) · picture reader 865.5 MB, in the download' : 'Liest Bilder (Vision) · Bildleser 865,5 MB, im Download';
    await open(page, 'pairs=edge0', lang);
    await expect(page.locator('[data-fact="engine"]').first()).toContainText('Edge0');
    await expect(imagesRow(page)).toHaveCount(1);
    await expect(imagesRow(page)).toContainText(on);
    await expect(tagsOf(page).first()).toBeVisible();
    // The reader takes nothing of the card or the memory the pair needs: no cost of either is named for it, whatever the state asked for.
    for (const kind of ['memory', 'room']) {
      await open(page, `pairs=edge0&pairvision=${kind}`, lang);
      await expect(imagesRow(page), kind).toContainText(on);
    }
    // Only the disk can leave it off.
    await open(page, 'pairs=edge0&pairvision=disk', lang);
    await expect(imagesRow(page)).toContainText(lang === 'en' ? 'Off at first · no room on the disk for the picture reader (865.5 MB)' : 'Zunächst aus · auf dem Datenträger fehlt der Platz für den Bildleser (865,5 MB)');
    await expect(tagsOf(page)).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await page.setViewportSize({ width: 800, height: 520 });
    await imagesRow(page).scrollIntoViewIfNeeded();
    await expect(imagesRow(page)).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
  });
}
