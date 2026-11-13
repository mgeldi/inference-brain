import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, shotPath, watch } from './helpers.ts';

// T-09U: the Expert view reads the library. The preview over raw arguments that are typed and not
// saved lists the arguments no typed field holds, and the facts say what each choice of a setting
// can be: locked by the engine, by the build with the build that has it (or none), or unknown. The
// fixture stands in for the shell here (`?facts=sparse` is a library that can tell little); the
// shell's own answers are held to the same words by `src/api/__tests__/expertWire.test.ts` and the
// Rust tests of `desktop::facts`.

const MODEL = 'aster-35b-a3b';
const SHOT = 'model-detail-expert-library';
const RUN = 'model-detail-expert-library';

async function open(page: Page, query: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark&mode=expert#/models/${MODEL}`);
  await ready(page);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await rested(page);
  await expect(page.locator('#md-expert-head')).toBeVisible();
}

async function rested(page: Page): Promise<void> {
  await expect(page.locator('[aria-labelledby="md-rail-title"]')).toHaveAttribute('aria-busy', 'false');
}

const row = (page: Page, id: string): Locator => page.locator(`#md-x-${id}`);
const raw = (page: Page): Locator => page.locator('#md-raw-field');
const appended = (page: Page): Locator => page.getByRole('list', { name: 'Added as written' });

test('the raw arguments no typed field holds are listed as written, beside the conflicts', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=en&profile=full');

  // `--ctx-size` has a typed field (the memory) and is a conflict; the other two have none.
  await raw(page).fill('--ctx-size 131072 --no-mmap --chat-template-file qwen.jinja');
  await rested(page);

  await expect(page.getByRole('list', { name: 'Conflicts' }).getByRole('listitem')).toHaveText([/--ctx-size\s+overrides memory above/]);
  await expect(appended(page).getByRole('listitem')).toHaveText(['--no-mmap', '--chat-template-file qwen.jinja']);
  await expect(page.locator('#md-raw')).toContainText('No setting above covers these.');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  await page.locator('#md-raw').scrollIntoViewIfNeeded();
  await settled(page);
  await page.screenshot({ path: shotPath(RUN, SHOT, 'appended-dark-en') });

  // Arguments that all have a typed field list none.
  await raw(page).fill('--ctx-size 131072');
  await rested(page);
  await expect(appended(page)).toHaveCount(0);
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test('a library that can tell little locks a choice and says why, in its own words', async ({ page, baseURL }) => {
  const seen = await watch(page, baseURL ?? '');
  await open(page, 'scenario=ready&lang=en&profile=full&facts=sparse');

  const speculative = row(page, 'speculative');
  // The engine has no n-gram method: the choice is dimmed and the reason is on the page.
  await expect(speculative.getByRole('radio', { name: 'n-gram' })).toBeDisabled();
  await expect(speculative).toContainText('n-gram is not available: this engine has no such choice.');
  // A smaller model is there and its tokenizer is not compared: the draft model is "cannot tell".
  await expect(speculative.getByRole('radio', { name: 'Draft model' })).toBeDisabled();
  await expect(speculative).toContainText('Cannot tell for Draft model: a smaller model is on this PC, but this page does not compare its tokenizer with this one, so it is not offered.');
  // The TurboQuant type is in no build the library knows of.
  await expect(row(page, 'kv')).toContainText('turbo3 is not available: not in the active build');
  await expect(row(page, 'kv')).toContainText('no other build on this PC is known to have it.');
  await expect(row(page, 'kv').getByRole('radio', { name: 'q8_0' })).toBeEnabled();
  // A type the files of the build cannot say anything of is "cannot tell": it says so in its own lead, not
  // "not available", and the choice stays open (a guess must not block a choice that may be fine).
  await expect(row(page, 'kv')).toContainText('Cannot tell for turbo4: the files that decide this cannot be read here.');
  await expect(row(page, 'kv')).not.toContainText('turbo4 is not available');
  await expect(row(page, 'kv').getByRole('radio', { name: 'turbo4' })).toBeEnabled();
  await expect(row(page, 'kv').getByRole('radio', { name: 'turbo3' })).toBeDisabled();
  expect(await overflow(page)).toBeLessThanOrEqual(0);
  expect(await seriousViolations(page)).toEqual([]);
  await row(page, 'kv').scrollIntoViewIfNeeded();
  await settled(page);
  await page.screenshot({ path: shotPath(RUN, SHOT, 'sparse-dark-en') });
  expect(seen.problems).toEqual([]);
  expect(seen.foreign).toEqual([]);
});

test('the same facts in German keep the words of the library and add none of the page', async ({ page }) => {
  await open(page, 'scenario=ready&lang=de&profile=full&facts=sparse');

  await expect(row(page, 'speculative')).toContainText('diese Engine kennt diese Auswahl nicht.');
  await expect(row(page, 'speculative')).toContainText('vergleicht seinen Tokenizer nicht mit diesem');
  await expect(row(page, 'kv')).toContainText('kein anderer Build auf diesem PC ist bekannt');
  await expect(row(page, 'kv')).toContainText('Keine Aussage möglich zu turbo4: die Dateien, die das entscheiden, lassen sich hier nicht lesen.');
  expect(await overflow(page)).toBeLessThanOrEqual(0);
});

test('the default facts keep the build that has the type in the sentence', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&profile=full');

  await expect(row(page, 'kv')).toContainText('only in the llama.cpp build “turboquant”');
  await expect(row(page, 'speculative').getByRole('radio', { name: 'n-gram' })).toBeEnabled();
});
