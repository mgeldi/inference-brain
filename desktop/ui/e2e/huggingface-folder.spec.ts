import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath } from './helpers.ts';

// A repository that is one released model folder (Edge0's) on the Hugging Face tab: the search
// lists the folder as what it is (its size, no "Images" tag, no bar, no verdict made from one file),
// and the open page says how it is added and offers no file and no download. The fixture hub
// (`fixtureHuggingFace.ts`) has the four released folders and an ordinary GGUF repository of the
// same maker whose long quant name used to push the verdict out of its line. Screenshots go to
// target/desktop-shots/huggingface/ (huggingface-edge0-<state>-<lang>.png).

type Lang = 'en' | 'de';

const Q3K = 'Edge0-145B-q3k';
const NVFP4 = 'Edge0-145B-NVFP4';
const PREVIEW = 'Edge0-35B-A3B-preview-GGUF';

const WORDS = {
  en: {
    results: 'Search results',
    tag: 'Edge0 folder',
    images: 'Images',
    licence: 'The licence the author states on the model page: other: edge0-community-model-1.0',
    fits: 'Folder fits this PC',
    unknown: 'Fit not known',
    fileFits: 'File fits the graphics card',
    size68: /^98\.1.GB in 68 files$/,
    size20: /^105.GB in 20 files$/,
    back: 'Back to results',
    folder: 'Model folder',
    versions: 'Version (quant)',
    how: /press “Set up” on “Edge0 145B Q3_K” under Models, Suitable for this PC/,
    howNone: /if the folder is already on this PC, add it with “Add model”, then “On this PC”\.$/,
    download: /^Download/,
  },
  de: {
    results: 'Suchergebnisse',
    tag: 'Edge0-Ordner',
    images: 'Bilder',
    licence: 'Die Lizenz, die der Autor auf der Modellseite nennt: other: edge0-community-model-1.0',
    fits: 'Ordner passt auf diesen PC',
    unknown: 'Passform unbekannt',
    fileFits: 'Datei passt auf die Grafikkarte',
    size68: /^98,1.GB in 68 Dateien$/,
    size20: /^105.GB in 20 Dateien$/,
    back: 'Zurück zu den Treffern',
    folder: 'Modellordner',
    versions: 'Version (Quant)',
    how: /bei „Edge0 145B Q3_K“ unter Modelle, Passend für diesen PC, „Einrichten“ drücken/,
    howNone: /Liegt der Ordner schon auf diesem PC, wird er mit „Modell hinzufügen“, dann „Auf diesem PC“ hinzugefügt\.$/,
    download: /herunterladen$/,
  },
} as const;

async function openHub(page: Page, lang: Lang): Promise<Locator> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&lang=${lang}&theme=dark&hf=fast#/models`);
  await ready(page);
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  const panel = page.getByRole('dialog');
  await expect(panel).toBeVisible();
  await panel.getByRole('tab').last().click();
  await expect(panel.getByRole('search')).toBeVisible();
  return panel;
}

async function search(panel: Locator, lang: Lang): Promise<Locator> {
  await panel.getByRole('searchbox').fill('edge0');
  await panel.getByRole('searchbox').press('Enter');
  const list = panel.getByRole('region', { name: WORDS[lang].results });
  await expect(list).toBeVisible();
  return list;
}

async function shot(page: Page, name: string, lang: Lang): Promise<void> {
  await settled(page);
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page), name).toEqual([]);
  await page.screenshot({ path: shotPath('huggingface', 'huggingface', `edge0-${name}-${lang}`) });
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test.describe(`the Edge0 folders on the Hugging Face tab (${lang})`, () => {
    test('a_folder_is_listed_as_the_folder_with_its_size_and_nothing_of_a_quant', async ({ page }) => {
      // Tall enough for the whole list, the ordinary GGUF repository below the folders included.
      await page.setViewportSize({ width: 1440, height: 1100 });
      const panel = await openHub(page, lang);
      const list = await search(panel, lang);
      const rows = list.getByRole('listitem');
      await expect(rows).toHaveCount(5);
      for (const name of [Q3K, NVFP4, 'Edge0-120B-q3k', 'Edge0-120B-NVFP4']) {
        const row = rows.filter({ has: page.getByRole('button', { name, exact: true }) });
        await expect(row.getByText(words.tag, { exact: true })).toBeVisible();
        // Nothing of a file: no "Images" tag, no fit bar, no GGUF name, no verdict from a file's size.
        await expect(row.getByText(words.images, { exact: true })).toHaveCount(0);
        await expect(row.getByRole('img')).toHaveCount(0);
        await expect(row).not.toContainText('model-skeleton');
        await expect(row).not.toContainText(words.fileFits);
      }
      // The size is the whole folder's: the setup entry's 98.1 GB in 68 files, and 20 files for NVFP4.
      const q3k = rows.filter({ has: page.getByRole('button', { name: Q3K, exact: true }) });
      const nvfp4 = rows.filter({ has: page.getByRole('button', { name: NVFP4, exact: true }) });
      await expect(q3k.getByText(words.size68)).toBeVisible();
      await expect(nvfp4.getByText(words.size20)).toBeVisible();
      // The verdict is the shipped entry's own, and none where no entry sets the folder up.
      await expect(q3k.getByText(words.fits, { exact: true })).toBeVisible();
      await expect(nvfp4.getByText(words.unknown, { exact: true })).toBeVisible();
      // The licence tag is cut with an ellipsis; its tip says all of it.
      await expect(q3k.locator('[title]', { hasText: 'edge0-community' }).first()).toHaveAttribute('title', words.licence);
      await shot(page, 'list', lang);
    });

    test('the_verdict_of_a_long_quant_name_keeps_its_words', async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 1100 });
      const panel = await openHub(page, lang);
      const list = await search(panel, lang);
      const row = list.getByRole('listitem').filter({ has: page.getByRole('button', { name: PREVIEW, exact: true }) });
      const verdict = row.getByText(words.fileFits, { exact: true });
      await expect(verdict).toBeVisible();
      // The long file name is what gives way (an ellipsis), not the words beside it.
      const box = await verdict.boundingBox();
      expect(box?.height ?? 0).toBeLessThan(24);
      const quant = row.locator('span.truncate', { hasText: 'Edge0-35B-A3B-preview-lossless' });
      await expect(quant).toBeVisible();
      expect(await quant.evaluate((element) => element.scrollWidth <= element.clientWidth + 1 || getComputedStyle(element).textOverflow === 'ellipsis')).toBe(true);
      // The size after it is whole, and inside the row.
      const size = row.getByText(lang === 'en' ? /· 18\.2.GB$/ : /· 18,2.GB$/);
      await expect(size).toBeVisible();
      const [sizeBox, rowBox] = [await size.boundingBox(), await row.boundingBox()];
      expect((sizeBox?.x ?? 0) + (sizeBox?.width ?? 0)).toBeLessThanOrEqual((rowBox?.x ?? 0) + (rowBox?.width ?? 0));
    });

    test('an_open_folder_says_how_it_is_added_and_offers_no_file_and_no_download', async ({ page }) => {
      const panel = await openHub(page, lang);
      const list = await search(panel, lang);
      await list.getByRole('button', { name: Q3K, exact: true }).click();
      await expect(panel.getByRole('heading', { level: 3, name: Q3K })).toBeVisible();
      await expect(panel.getByRole('heading', { level: 4, name: words.folder })).toBeVisible();
      await expect(panel.getByText(words.size68)).toBeVisible();
      await expect(panel.getByText(words.how)).toBeVisible();
      await expect(panel.getByText(words.versions)).toHaveCount(0);
      await expect(panel.getByRole('radio')).toHaveCount(0);
      await expect(panel.getByText(words.images, { exact: true })).toHaveCount(0);
      await expect(page.getByRole('button', { name: words.download })).toHaveCount(0);
      await shot(page, 'detail-setup', lang);

      // A folder no shipped entry sets up can only be added from this PC.
      await panel.getByRole('button', { name: words.back }).click();
      await list.getByRole('button', { name: NVFP4, exact: true }).click();
      await expect(panel.getByText(words.howNone)).toBeVisible();
      await expect(panel.getByText(words.how)).toHaveCount(0);
      await expect(page.getByRole('button', { name: words.download })).toHaveCount(0);
      await shot(page, 'detail-no-setup', lang);
    });
  });
}
