import { expect, test, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// A repository whose files hold a picture reader (a projector file) carries the tag "Images" in the
// results and when it is open, and a download that added a row says what became of the reader beside
// it (`?hfvision=on|off|failed`, `fixtureHuggingFace.ts`). Screenshots go to
// target/desktop-shots/huggingface-vision/<name>.png.

const LANGS = ['en', 'de'] as const;
type Lang = (typeof LANGS)[number];

const WORDS = {
  en: { tag: 'Images', add: 'Add model', search: 'Search', download: 'Download' },
  de: { tag: 'Bilder', add: 'Modell hinzufügen', search: 'Suchen', download: 'Herunterladen' },
} as const;

const LINES = {
  on: { en: 'Reads images: the picture reader was fetched with it.', de: 'Liest Bilder: Der Bildleser wurde mitgeladen.' },
  off: {
    en: 'Images are off: the picture reader does not fit easily. “Understand images” on the model’s page switches them on.',
    de: 'Bilder sind aus: Der Bildleser passt nicht ohne Weiteres. „Bilder verstehen“ auf der Modellseite schaltet sie ein.',
  },
  failed: {
    en: 'The picture reader could not be fetched. The model works without it; “Understand images” on its page tries again.',
    de: 'Der Bildleser ließ sich nicht laden. Das Modell läuft ohne ihn; „Bilder verstehen“ auf seiner Seite versucht es erneut.',
  },
} as const;

async function search(page: Page, lang: Lang, query: string, text: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&theme=dark&lang=${lang}&hf=fast${query === '' ? '' : `&${query}`}#/models`);
  await ready(page);
  await page.getByRole('button', { name: WORDS[lang].add }).first().click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('tab', { name: 'Hugging Face' }).click();
  await dialog.getByRole('searchbox').or(dialog.getByRole('textbox').first()).fill(text);
  await dialog.getByRole('button', { name: WORDS[lang].search, exact: true }).click();
}

for (const lang of LANGS) {
  test(`a repository with a picture reader is tagged in the results and when it is open (${lang})`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await search(page, lang, '', 'acme-labs');
    const dialog = page.getByRole('dialog');
    const aster = dialog.getByRole('listitem').filter({ hasText: 'Aster' });
    await expect(aster.getByText(WORDS[lang].tag, { exact: true })).toBeVisible();
    // No other repository of the hub's answer has the tag.
    await expect(dialog.getByRole('listitem').filter({ hasNotText: 'Aster' }).getByText(WORDS[lang].tag, { exact: true })).toHaveCount(0);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    await settled(page);
    await page.screenshot({ path: shotPath('huggingface-vision', 'results', `tag-${lang}`) });
    await aster.getByRole('button').first().click();
    await expect(dialog.getByRole('heading', { level: 3 }).filter({ hasText: 'Aster' })).toBeVisible();
    await expect(dialog.getByText(WORDS[lang].tag, { exact: true })).toBeVisible();
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('huggingface-vision', 'repository', `tag-${lang}`) });
    expect(seen.problems).toEqual([]);
  });

  for (const word of ['on', 'off', 'failed'] as const) {
    test(`the download of such a model says what became of the picture reader: ${word} (${lang})`, async ({ page }) => {
      await search(page, lang, `hfvision=${word}`, 'acme-labs');
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('listitem').filter({ hasText: 'Aster' }).getByRole('button').first().click();
      await dialog.getByRole('button', { name: WORDS[lang].download }).first().click();
      await expect(dialog.getByText(LINES[word][lang])).toBeVisible({ timeout: 30_000 });
      expect(await overflow(page)).toBeLessThanOrEqual(0);
      await settled(page);
      await page.screenshot({ path: shotPath('huggingface-vision', 'done', `${word}-${lang}`) });
    });
  }
}
