import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Locator, type Page } from '@playwright/test';

import { calls, overflow, ready, seriousViolations, settled, watch } from './helpers.ts';

// Task UI6: the models list and settings polish, in one fixture run.
//   F9  a download that added its row ends on that model's page, and the toast for a person who
//       walked away offers "Open"
//   F10 the sort menu gains "Newest first" / "Oldest first", by the date the file arrived, and the
//       choice is kept like the cards-or-list toggle
//   F11 Settings → General shows the models folder as the full resolved path, cut in the middle, and
//       opens it in the desktop's file manager
//   F12 the strict configuration check is read as one row per model, with the count on top
//   F17 the setup asks for the electricity price on its last step, and only while no price is set
//
// Fixture mode, headless Chromium, 1280 x 860 dark. The shots the brief names go to
// `target/agent/shots/ui6-<what>-<lang>.png`. No spec reaches the network, the daemon or port 8081.

const SHOTS = resolve(import.meta.dirname, '../../../target/agent/shots');
mkdirSync(SHOTS, { recursive: true });

/** The brief's shot: `target/agent/shots/ui6-<name>.png`. */
async function shot(page: Page, name: string): Promise<void> {
  await page.screenshot({ path: resolve(SHOTS, `ui6-${name}.png`) });
}

test.use({ viewport: { width: 1280, height: 860 } });

const WORDS = {
  en: {
    models: 'Models',
    sort: 'Sort order',
    fit: 'Sorted by what fits',
    newest: 'Newest first',
    oldest: 'Oldest first',
    // AA3 added "Recommended" as the first entry, and the menu now carries a foot line that
    // explains the order a person is on: the entries themselves are the orders' names.
    sortItems: [
      'Recommended',
      'Sorted by what fits',
      'Sorted by decode speed',
      'Sorted by prompt speed',
      'Sorted by name',
      'Sorted by size',
      'Newest first',
      'Oldest first',
    ],
    added: /is added to your models/,
    download: /^Download( |$)/,
    attention: /Needs attention/,
    invalid: 'Enter a price such as',
    settings: 'Settings',
    folder: 'Models folder',
    open: 'Open',
    change: 'Change…',
    diagnostics: 'Diagnostics',
    check: 'Check configuration',
    run: 'Check',
    strict: 'Check every model strictly',
    // The reason of a strict check's row, in the page's language: the check sends each finding as a
    // code and the window words it (PL1); the English page shows the check's own words.
    reason: 'backend executable missing or not executable',
    fix: 'Needs a fix',
    needFix: '3 of 9 models need a fix',
    price: 'Electricity price',
    amount: 'Price',
    save: 'Save',
    later: 'Later',
    addModel: /^Add model/,
    close: 'Close',
  },
  de: {
    models: 'Modelle',
    sort: 'Sortierung',
    fit: 'Sortiert danach, was passt',
    newest: 'Neueste zuerst',
    oldest: 'Älteste zuerst',
    sortItems: [
      'Empfohlen',
      'Sortiert danach, was passt',
      'Sortiert nach Antworttempo',
      'Sortiert nach Prompt-Tempo',
      'Sortiert nach Name',
      'Sortiert nach Größe',
      'Neueste zuerst',
      'Älteste zuerst',
    ],
    added: /ist zu den Modellen hinzugefügt/,
    download: /herunterladen$/i,
    attention: /Braucht Aufmerksamkeit/,
    invalid: 'Einen Preis wie',
    settings: 'Einstellungen',
    folder: 'Modellordner',
    open: 'Öffnen',
    change: 'Ändern…',
    diagnostics: 'Diagnose',
    check: 'Konfiguration prüfen',
    run: 'Prüfen',
    strict: 'Alle Modelle streng prüfen',
    reason: 'Das Engine-Programm fehlt oder ist nicht ausführbar',
    fix: 'Muss behoben werden',
    needFix: '3 von 9 Modellen müssen behoben werden',
    price: 'Strompreis',
    amount: 'Preis',
    save: 'Speichern',
    later: 'Später',
    addModel: /^Modell hinzufügen/,
    close: 'Schließen',
  },
} as const;

/** Opens a fixture page in dark mode and waits until it has drawn. */
async function open(page: Page, query: string, route: string): Promise<void> {
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.goto(`/?${query}&theme=dark#${route}`);
  await ready(page);
}

/** Every action the page sends from now on. */
async function recordActions(page: Page): Promise<void> {
  await page.evaluate(() => {
    const api = Reflect.get(window, 'ibFixture') as { dispatch: (action: unknown) => Promise<string> };
    const sent: unknown[] = [];
    Reflect.set(window, 'ibSent', sent);
    const dispatch = api.dispatch.bind(api);
    api.dispatch = (action) => {
      sent.push(action);
      return dispatch(action);
    };
  });
}

async function sentActions(page: Page): Promise<Record<string, unknown>[]> {
  return page.evaluate(() => [...(Reflect.get(window, 'ibSent') as Record<string, unknown>[])]);
}

const notices = (page: Page): Locator =>
  page.getByRole('region', { name: /Notifications|Benachrichtigungen/, includeHidden: true }).getByRole('listitem', { includeHidden: true });

/**
 * Words of `scope` that are cut off by their own box **without** a title that carries the whole of
 * them: text that simply disappears. A value that truncates on purpose (a long path) says the whole
 * in its tooltip and is not counted. The screenshots of this spec cannot be read by the agent that
 * wrote it — its model has no image input — so the layout is measured on the live page, here at the
 * size the brief names.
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

/** Two boxes that overlap on the page, in the part a person reads. */
function overlaps(a: Locator, b: Locator): Promise<boolean> {
  return Promise.all([a.boundingBox(), b.boundingBox()]).then(([left, right]) => {
    if (left === null || right === null) return false;
    return !(
      left.x + left.width <= right.x ||
      right.x + right.width <= left.x ||
      left.y + left.height <= right.y ||
      right.y + right.height <= left.y
    );
  });
}

/** The models of the list, in the order the page shows them. */
async function listedModels(page: Page): Promise<string[]> {
  return page.getByRole('main').getByRole('heading', { level: 3 }).evaluateAll((heads) => heads.map((head) => head.textContent.trim()));
}

const sortSelect = (page: Page, label: string): Locator => page.getByRole('combobox', { name: label });
const settingRow = (page: Page, id: string): Locator => page.locator(`[data-setting="${id}"]`);

// --- F10: the sort menu, the date orders, and the kept choice ----------------------------------------

for (const lang of ['en', 'de'] as const) {
  test(`the sort menu offers the two date orders and lists the newest file first, in ${lang}`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`, '/models');
    await recordActions(page);

    // The menu says eight orders (AA3 added "Recommended", MS1 the two speed orders); the two date
    // orders read the date the file arrived on this PC.
    await sortSelect(page, words.sort).click();
    expect(await page.getByRole('option').allTextContents()).toEqual(words.sortItems);
    await shot(page, `sort-menu-${lang}`);
    await page.getByRole('option', { name: words.newest, exact: true }).click();
    // The ready scenario's dates: the Swift pack is the newest file, aster-35b-a3b the oldest; the three
    // rows without a file of their own stand at the end.
    await expect.poll(() => listedModels(page)).toEqual([
      'Swift 1.5 IQ3_S',
      'Halo E4B',
      'Ember Flash',
      'Dune Scout 17B-16E',
      'Borealis 27B',
      'Aster 35B-A3B',
      'Cinder 27B',
      'Fjord 120B',
      'Gale Code 24B',
    ]);
    // The choice is kept like the cards-or-list toggle: the shell is asked to write it.
    expect(await sentActions(page)).toEqual([]);
    expect(await calls(page)).toContain('prefs.set');

    // The choice is the page's and the shell's: the select says it, and the shell is asked to keep
    // it — the same way it is asked to keep the cards-or-list toggle.
    await expect(sortSelect(page, words.sort)).toContainText(words.newest);
    expect(await calls(page)).toContain('prefs.set');
    expect(
      await page.evaluate(async () => {
        const api = Reflect.get(window, 'ibFixture') as { prefs: { get: () => Promise<{ models_sort: string }> } };
        return (await api.prefs.get()).models_sort;
      }),
    ).toBe('newest');

    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    // The words of the sort control itself: the chosen order is named there, and it must not be cut.
    expect(await clipped(sortSelect(page, words.sort))).toEqual([]);
    expect(await seriousViolations(page)).toEqual([]);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('the oldest order puts the rows with no date last, and the order survives the filter chips', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en', '/models');
  await sortSelect(page, WORDS.en.sort).click();
  await page.getByRole('option', { name: WORDS.en.oldest, exact: true }).click();
  await expect.poll(() => listedModels(page)).toEqual([
    'Aster 35B-A3B',
    'Borealis 27B',
    'Dune Scout 17B-16E',
    'Ember Flash',
    'Halo E4B',
    'Swift 1.5 IQ3_S',
    'Cinder 27B',
    'Fjord 120B',
    'Gale Code 24B',
  ]);
  // The undated rows are the ones the "Needs attention" chip shows: they stay last, not first.
  await page.getByRole('tab', { name: WORDS.en.attention }).click();
  await expect.poll(() => listedModels(page)).toEqual(['Cinder 27B', 'Fjord 120B']);
});

// --- F11: the models folder: the full path, cut in the middle, and the way to open it ----------------

for (const lang of ['en', 'de'] as const) {
  test(`the models folder row shows the resolved path and opens it (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}`, '/settings');
    await expect(settingRow(page, 'general-language')).toBeVisible();

    const row = settingRow(page, 'general-models-folder');
    await row.scrollIntoViewIfNeeded();
    const code = row.locator('code');
    const full = await code.getAttribute('title');
    if (full === null) throw new Error('the row must carry the whole path as the tooltip of the path it shows');
    expect(full).toBe('~/.local/share/inference-brain/models');
    // A path is shown cut in the middle, with the whole of it as the tooltip; the mono face is the
    // design system's for a literal.
    await expect(code).toHaveClass(/font-mono/);
    const shown = (await code.textContent()) ?? '';
    expect(shown.length).toBeLessThanOrEqual(full.length + 1);
    expect(shown.startsWith('~/.local/share')).toBe(true);
    expect(shown.endsWith('models')).toBe(true);

    // The row keeps its "Change…" and gains the file manager's "Open", beside it.
    await expect(row.getByRole('button', { name: words.change, exact: true })).toBeVisible();
    await row.getByRole('button', { name: words.open, exact: true }).click();
    expect(await calls(page)).toContain('shell.openModelsFolder');

    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    // The two buttons of the row stand beside each other, and the path keeps its full text in the
    // tooltip of the code that shows it.
    expect(await overlaps(row.getByRole('button', { name: words.change, exact: true }), row.getByRole('button', { name: words.open, exact: true }))).toBe(false);
    expect(await clipped(row)).toEqual([]);
    expect(await seriousViolations(page)).toEqual([]);
    await shot(page, `models-folder-${lang}`);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

// --- F12: the strict check, one row per model, with the count on top --------------------------------

for (const lang of ['en', 'de'] as const) {
  test(`the strict check reads as one row per model, and says how many need a fix (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&doctor=validation`, '/settings');
    await expect(settingRow(page, 'general-language')).toBeVisible();

    const row = settingRow(page, 'diagnostics-check');
    await row.scrollIntoViewIfNeeded();
    await row.getByRole('button', { name: words.strict, exact: true }).click();

    // The count line stands on top; the rows are the models, not one red block of text.
    await expect(row.locator('[data-need-fix]')).toHaveText(words.needFix);
    const items = row.getByRole('list').getByRole('listitem');
    await expect(items).toHaveCount(3);
    await expect(items.nth(0)).toHaveAttribute('data-model', 'aster-35b-a3b');
    // The name the person sees on their list, the reason under it, the path in mono.
    await expect(items.nth(0)).toContainText('Aster 35B-A3B');
    await expect(items.nth(0)).toContainText(words.reason);
    await expect(items.nth(0).locator('code')).toHaveText('~/.local/share/inference-brain/runtimes/llama-cpp/server');
    await expect(items.nth(1)).toContainText('Borealis 27B');
    await expect(items.nth(2)).toContainText('Cinder 27B');
    for (const index of [0, 1, 2]) await expect(items.nth(index)).toHaveAttribute('data-status', 'fix');
    // The whole sentence is not shown again as a block of text beside the rows.
    await expect(row.getByRole('status')).not.toContainText('error: doctor validation failed');

    // The count line stands above the rows, and no row's words are cut away.
    const count = await row.locator('[data-need-fix]').boundingBox();
    const first = await items.nth(0).boundingBox();
    expect(count !== null && first !== null && count.y + count.height <= first.y + 1).toBe(true);
    await settled(page);
    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(await clipped(row)).toEqual([]);
    expect(await seriousViolations(page)).toEqual([]);
    await row.scrollIntoViewIfNeeded();
    await shot(page, `doctor-rows-${lang}`);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('a check whose text is not the strict verdict keeps the lines it always showed', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en', '/settings');
  const row = settingRow(page, 'diagnostics-check');
  await row.scrollIntoViewIfNeeded();
  await row.getByRole('button', { name: WORDS.en.run, exact: true }).click();

  await expect(row.getByRole('list').getByRole('listitem')).toHaveCount(3);
  await expect(row.locator('[data-need-fix]')).toHaveCount(0);
  await expect(row.getByRole('listitem').nth(2)).toContainText(WORDS.en.fix);
});

// --- F17: the setup asks for the electricity price, and only while none is set ----------------------

for (const lang of ['en', 'de'] as const) {
  test(`the last step asks for the price, saves it, and says "Later" in words (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&price=none`, '/wizard');
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    const card = page.locator('[data-price-card]');
    await expect(card).toBeVisible();
    await expect(card).toContainText(words.price);
    await recordActions(page);

    // A field that is no price is said, and nothing is sent.
    await card.getByRole('textbox', { name: words.amount }).fill('abc');
    await card.getByRole('button', { name: words.save, exact: true }).click();
    expect(await sentActions(page)).toEqual([]);
    await expect(card).toContainText(words.invalid);

    await card.getByRole('textbox', { name: words.amount }).fill(lang === 'en' ? '0.32' : '0,32');
    await settled(page);
    // The field and the two buttons of the card: no overlap, no cut words.
    const field = card.getByRole('textbox', { name: words.amount });
    expect(await overlaps(field, card.getByRole('button', { name: words.save, exact: true }))).toBe(false);
    expect(await overlaps(card.getByRole('button', { name: words.save, exact: true }), card.getByRole('button', { name: words.later, exact: true }))).toBe(false);
    expect(await clipped(card)).toEqual([]);
    expect(await seriousViolations(page)).toEqual([]);
    await shot(page, `onboarding-price-${lang}`);
    await card.getByRole('button', { name: words.save, exact: true }).click();
    expect(await sentActions(page)).toEqual([
      { action: 'control', command: { action: 'set_tariff', per_kwh: 0.32, currency: 'EUR', applies: 'whole_history' } },
    ]);
    // The price is set, so the card has nothing left to ask about.
    await expect(card).toHaveCount(0);

    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}

test('"Later" skips the question for this window, and a price that is set asks nothing', async ({ page }) => {
  await open(page, 'scenario=ready&lang=en&price=none', '/wizard');
  const card = page.locator('[data-price-card]');
  await expect(card).toBeVisible();
  await card.getByRole('button', { name: WORDS.en.later, exact: true }).click();
  await expect(card).toHaveCount(0);
  // Nothing was sent for it.
  expect(await calls(page)).not.toContain('dispatch control');

  await open(page, 'scenario=ready&lang=en', '/wizard');
  await expect(page.locator('[data-price-card]')).toHaveCount(0);
});

// --- F9: the download that added a row ends on that model\'s page -----------------------------------

/** Opens the panel\'s Hugging Face tab, searches for borealis, chooses a version and starts the download. */
async function startDownload(page: Page, words: (typeof WORDS)[keyof typeof WORDS], panel: Locator): Promise<void> {
  await page.getByRole('main').locator('button:has(svg.lucide-plus)').first().click();
  await expect(panel).toBeVisible();
  await panel.getByRole('tab').last().click();
  const box = panel.getByRole('searchbox');
  await box.fill('borealis');
  await box.press('Enter');
  await panel.getByRole('region', { name: /Search results|Suchergebnisse/ }).getByRole('button', { name: 'borealis-27b-it-GGUF', exact: true }).click();
  await panel.getByRole('radio', { name: /Q4_K_M/ }).click();
  await panel.getByRole('button', { name: words.download }).click();
}

for (const lang of ['en', 'de'] as const) {
  test(`a download that added its row opens that model's page when the panel is left (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&hf=fast`, '/models');
    const panel = page.getByRole('dialog');
    await startDownload(page, words, panel);
    // The panel says how it ended, in place, before anybody leaves it.
    await expect(panel.getByText(words.added).first()).toBeVisible({ timeout: 15_000 });
    await settled(page);
    await shot(page, `added-in-place-${lang}`);

    // Leaving the panel lands on the model the download wrote.
    await panel.getByRole('button', { name: words.close, exact: true }).last().click();
    await expect(page).toHaveURL(/#\/models\/borealis-27b-2$/);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await shot(page, `added-open-${lang}`);

    expect(await overflow(page)).toBeLessThanOrEqual(0);
    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });

  test(`the toast of a download that ended with no panel open offers "Open" for the model (${lang})`, async ({ page, baseURL }) => {
    const words = WORDS[lang];
    const seen = await watch(page, baseURL ?? '');
    await open(page, `scenario=ready&lang=${lang}&hf=fast`, '/models');
    await startDownload(page, words, page.getByRole('dialog'));
    // The sheet closes while the bytes come down: no panel follows the job when it ends.
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();

    const notice = notices(page).filter({ hasText: /Borealis 27B|borealis-27b/ });
    await expect(notice).toHaveCount(1, { timeout: 15_000 });
    const openButton = notice.getByRole('button', { name: words.open, exact: true });
    await expect(openButton).toBeVisible();
    await shot(page, `added-toast-${lang}`);
    await openButton.click();
    await expect(page).toHaveURL(/#\/models\/borealis-27b-2$/);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    expect(seen.problems).toEqual([]);
    expect(seen.foreign).toEqual([]);
  });
}
