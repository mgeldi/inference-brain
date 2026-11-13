import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// PL1: no English sentence in the German window. The two screens the orchestrator found in German
// screenshots: the model page's Expert view, where the offload rules stood under a German label with
// an English note, and Settings → Diagnostics, where the strict check's reason under every model was
// the daemon's English text. Both are drawn from a **code** the shell sends (`lift::LiftError::refusal`
// and `PreflightIssue::code`) and worded by the catalogs, in English and in German. What the shell
// sends as free text only is shown as it stands, behind a lead that marks it as its words.
//
// Fixture mode, headless Chromium, 1280 x 860 dark de. No spec reaches the network, the daemon or
// port 8081. The shots the brief names go to `target/agent/shots/pl1-<what>.png`.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

/** The brief's shot: `target/agent/shots/pl1-<name>.png`. */
async function shot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `pl1-${name}.png`) });
}

test.use({ viewport: { width: 1280, height: 860 } });

/** Opens a fixture page in dark mode and waits until it has drawn. */
async function open(page: Page, query: string, route: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
}

const settingRow = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);
const placementRow = (page: Page): Locator => page.locator('#md-x-placement');

/**
 * Words of `scope` that are cut off by their own box **without** a title that carries the whole of
 * them: text that simply disappears. The longer German words must not be clipped. A node with a
 * `title` states its whole text elsewhere and is not counted.
 */
function clipped(scope: Locator): Promise<string[]> {
  return scope.evaluate((root) =>
    [...root.querySelectorAll('*')]
      .filter((node) => {
        if (node.childElementCount > 0) return false;
        const text = node.textContent.trim();
        if (text === '' || node.getAttribute('title') !== null) return false;
        const box = node.getBoundingClientRect();
        return box.width > 0 && node.scrollWidth > Math.ceil(box.width) + 1;
      })
      .map((node) => `${node.tagName.toLowerCase()}:${node.textContent.trim().slice(0, 40)}`),
  );
}

/** The English sentences the window owns, in any of its areas. The technical words it keeps (a cache
 * type, `args`, `Slots`) are not listed: they stand in both languages by design (D-049). */
const ENGLISH = [
  'cannot be written in the order',
  'the first rule that matches a tensor',
  'is not a count the server accepts',
  'has no place in the typed profile',
  'Engine says:',
  'The check says:',
  'backend executable missing or not executable',
  'requires a model file',
  'launch has no model artifact',
  'Needs a fix',
  'This engine has no such setting',
  'Locked by the engine',
];

/** None of `words` appears in `scope`'s text. */
async function expectNoEnglish(scope: Locator, words: readonly string[] = ENGLISH): Promise<void> {
  const text = (await scope.innerText()).replace(/\s+/gu, ' ');
  const found = words.filter((word) => text.includes(word));

  expect(found, `the German page shows the window's own English text: ${text}`).toEqual([]);
}

test.describe('the model page’s Expert view in German', () => {
  test('the offload rules speak German under their German label, and the row shows no English sentence', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&lang=de&mode=expert&profile=full&probe=done', '/models/aster-35b-a3b');
    await expect(page.locator('#md-expert-head')).toBeVisible();

    const row = placementRow(page);
    await row.scrollIntoViewIfNeeded();
    // The label, the note the shell refuses as a code, and the way out — all German.
    await expect(row).toContainText('Auslagerungsregeln');
    await expect(row).toContainText('`tensor_overrides` lässt sich nicht in der Reihenfolge schreiben');
    await expect(row).toContainText('die erste Regel, die einen Tensor trifft, entscheidet');
    await expect(row.getByRole('button', { name: 'Rohargumente bearbeiten' })).toBeVisible();
    // The same note in English is not on the page anywhere.
    await expectNoEnglish(page.locator('#md-profile'));
    await expect(row).not.toContainText('cannot be written');

    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    // The German words are longer than the English: nothing is cut, and the page does not overflow.
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await clipped(row)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await shot(page, 'expert-de');
  });

  test('a refusal of a knob no row names speaks German in the list of locked settings', async ({ page, baseURL }) => {
    await watch(page, baseURL ?? '');
    // A Strata row's picture reader is a flag of its arguments: the library refuses a typed edit of
    // the field, names the kind in its code, and the page words the code in German.
    await open(page, 'scenario=ready&engine=strata&lang=de&mode=expert', '/models/aster-35b-a3b');
    await expect(page.locator('#md-expert-head')).toBeVisible();

    const locked = page.locator('#md-x-locked');
    await locked.scrollIntoViewIfNeeded();
    await expect(locked).toContainText('`enabled` lässt sich nur über die Rohargumente einstellen');
    await expect(locked).not.toContainText('has no place in the typed profile');
    await expectNoEnglish(locked);

    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await clipped(locked)).toEqual([]);
    await shot(page, 'expert-locked-de');
  });
});

test.describe('Settings → Diagnostics in German', () => {
  test('the strict check words every model’s reason in German', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&lang=de&doctor=validation', '/settings');
    await expect(settingRow(page, 'general-language')).toBeVisible();

    const row = settingRow(page, 'diagnostics-check');
    await row.scrollIntoViewIfNeeded();
    await row.getByRole('button', { name: 'Alle Modelle streng prüfen', exact: true }).click();

    const items = row.getByRole('list').getByRole('listitem');
    await expect(items).toHaveCount(3);
    // The name the person sees, the reason in German, and the file the reason names.
    await expect(items.nth(0)).toContainText('Aster 35B-A3B');
    await expect(items.nth(0)).toContainText('Das Engine-Programm fehlt oder ist nicht ausführbar');
    await expect(items.nth(0).locator('code')).toHaveText('~/.local/share/inference-brain/runtimes/llama-cpp/server');
    await expectNoEnglish(row);
    // The count line above the rows is German too, and says how many models need a fix.
    await expect(row.locator('[data-need-fix]')).toContainText('von 9 Modellen');

    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await clipped(row)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await row.scrollIntoViewIfNeeded();
    await shot(page, 'doctor-strict-de');
  });

  test('the plain check shows the daemon’s own lines, marked as its words', async ({ page, baseURL }) => {
    const seen = await watch(page, baseURL ?? '');
    await open(page, 'scenario=ready&lang=de', '/settings');

    const row = settingRow(page, 'diagnostics-check');
    await row.scrollIntoViewIfNeeded();
    await row.getByRole('button', { name: 'Prüfen', exact: true }).click();

    const items = row.getByRole('list').getByRole('listitem');
    await expect(items).toHaveCount(3);
    // The doctor's lines are its own words; the window marks them and translates nothing.
    await expect(items.nth(0)).toContainText('Meldung der Prüfung: catalog loaded');
    await expect(items.nth(2)).toContainText('Muss behoben werden');
    // The row's own status words are German, the daemon's sentence is led as its own.
    await expectNoEnglish(row, ['The check says:', 'Needs a fix', 'Check configuration']);

    await settled(page);
    expect(await seriousViolations(page)).toEqual([]);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await clipped(row)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
    await row.scrollIntoViewIfNeeded();
    await shot(page, 'doctor-plain-de');
  });
});
