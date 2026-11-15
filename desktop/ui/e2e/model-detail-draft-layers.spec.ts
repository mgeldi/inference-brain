import { expect, test, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// The model page of a model that runs without its draft layers (MTP) while its setup would add them:
// the head says so in a warning note with "Make it faster" as the note's button, and the presets do
// not blame the file for a head it does not need. The fixture switch `?upgrade=<model key>` makes the
// library offer the draft layers for that row (`fixturePairs.ts`); the fixture's status states no
// draft layers. A row that does not run says nothing (the page cannot know how its next start goes),
// and a model with no MTP on offer keeps the sentence about its file. Screenshots go to
// target/desktop-shots/model-detail-draft-layers/ (`note-<lang>.png`).

const RUNNING = 'strata-swift-1-5-iq3-s';
/** A row of the fixture whose file has no MTP head. */
const NO_HEAD = 'dune-scout-17b';

const WORDS = {
  en: { note: 'This model runs without its draft layers (MTP) and is slower.', action: /Make it faster \(load MTP/, file: 'This model file has no look-ahead head (MTP).' },
  de: { note: 'Dieses Modell läuft ohne seine Entwurfsschichten (MTP) und ist langsamer.', action: /Schneller machen \(MTP nachladen/, file: 'Diese Modelldatei hat keinen Vorausschau-Kopf (MTP).' },
} as const;

async function open(page: Page, query: string, key: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?scenario=ready&${query}&theme=dark#/models/${key}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('#md-preset').getByRole('radiogroup')).toBeVisible();
}

for (const lang of ['en', 'de'] as const) {
  const words = WORDS[lang];

  test(`a running model without draft layers and with MTP on offer says so, with the action as the note's button, in ${lang}`, async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, `lang=${lang}&upgrade=${RUNNING}`, RUNNING);
    const note = page.locator('[data-draft-layers]');
    await expect(note).toContainText(words.note);
    await expect(note.getByRole('button', { name: words.action })).toBeVisible();
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await seriousViolations(page)).toEqual([]);
    await settled(page);
    await page.screenshot({ path: shotPath('model-detail-draft-layers', 'note', lang) });
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test(`a model that does not run offers the action and warns of nothing, and never blames its file, in ${lang}`, async ({ page }) => {
    await open(page, `lang=${lang}&upgrade=${NO_HEAD}`, NO_HEAD);
    await expect(page.locator('[data-upgrade]')).toBeVisible();
    await expect(page.locator('[data-draft-layers]')).toHaveCount(0);
    await expect(page.locator('#md-preset')).not.toContainText(words.file);
  });

  test(`a model with no MTP on offer keeps the sentence about its file, in ${lang}`, async ({ page }) => {
    await open(page, `lang=${lang}`, NO_HEAD);
    await expect(page.locator('[data-upgrade]')).toHaveCount(0);
    await expect(page.locator('[data-draft-layers]')).toHaveCount(0);
    await expect(page.locator('#md-preset')).toContainText(words.file);
  });
}
